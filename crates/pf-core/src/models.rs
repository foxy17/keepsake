//! Model manifest: where the face models come from and how to verify them.

use crate::api::DetectorModel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: Option<&'static str>,
    pub size: Option<u64>,
}

pub const SCRFD_10G: RemoteFile = RemoteFile {
    name: "scrfd_10g_bnkps.onnx",
    url: "https://huggingface.co/immich-app/antelopev2/resolve/main/detection/model.onnx",
    sha256: Some("5838f7fe053675b1c7a08b633df49e7af5495cee0493c7dcf6697200b85b5b91"),
    size: Some(16_923_827),
};

pub const GLINTR100: RemoteFile = RemoteFile {
    name: "glintr100.onnx",
    url: "https://huggingface.co/immich-app/antelopev2/resolve/main/recognition/model.onnx",
    sha256: Some("4ab1d6435d639628a6f3e5008dd4f929edf4c4124b1a7169e1048f9fef534cdf"),
    size: Some(260_665_334),
};

pub const SCRFD_2_5G: RemoteFile = RemoteFile {
    name: "scrfd_2.5g_bnkps.onnx",
    url: "https://huggingface.co/immich-app/buffalo_m/resolve/main/detection/model.onnx",
    sha256: Some("041f73f47371333d1d17a6fee6c8ab4e6aecabefe398ff32cca4e2d5eaee0af9"),
    size: Some(3_292_009),
};

/// `[detector, GLINTR100]`.
pub fn required(detector: DetectorModel) -> [&'static RemoteFile; 2] {
    match detector {
        DetectorModel::Scrfd10g => [&SCRFD_10G, &GLINTR100],
        DetectorModel::Scrfd2_5g => [&SCRFD_2_5G, &GLINTR100],
    }
}

// ------------------------------------------------------------ Extra photo analysis models
//
// Optional: downloaded only when the owner turns "Extra photo analysis" on. Each is pinned to a
// commit and was verified on 2026-12-07 by downloading it and hashing it. Licences are in
// THIRD-PARTY-NOTICES.md.

/// InsightFace `2d106det` (buffalo_l): 106 face landmarks, used for the eye contours.
pub const LANDMARK_2D106: RemoteFile = RemoteFile {
    name: "2d106det.onnx",
    url: "https://huggingface.co/public-data/insightface/resolve/33c1063c49c785b7652d3fd529f86fa4f149392b/models/buffalo_l/2d106det.onnx",
    sha256: Some("f001b856447c413801ef5c42091ed0cd516fcd21f2d6b79635b1e733a7109dbf"),
    size: Some(5_030_888),
};

/// eDifFIQA(T) from the OpenCV model zoo: face image quality.
pub const EDIFFIQA_TINY: RemoteFile = RemoteFile {
    name: "ediffiqa_tiny_jun2024.onnx",
    url: "https://huggingface.co/opencv/face_image_quality_assessment_ediffiqa/resolve/4fce5f6a5438b55a9f996a4e02164b63b849c587/ediffiqa_tiny_jun2024.onnx",
    sha256: Some("9426c899cc0f01665240cb7d9e7f98e18e24e456c178326c771a43da289bfc6a"),
    size: Some(7_272_678),
};

/// HSEmotion EfficientNet-B0 (8 emotions plus valence and arousal): smile.
pub const HSEMOTION_B0: RemoteFile = RemoteFile {
    name: "enet_b0_8_va_mtl.onnx",
    url: "https://raw.githubusercontent.com/sb-ai-lab/EmotiEffLib/af833487321c3efdcb1768a91a6c656a1986fdf6/models/affectnet_emotions/onnx/enet_b0_8_va_mtl.onnx",
    sha256: Some("c43e056ad388d4a8dc911832b8291435b2af537f967e5870ebd731574ec7e812"),
    size: Some(16_049_834),
};

/// The extra models: eye contours, face quality, smile.
pub const EXTRA: [&RemoteFile; 3] = [&LANDMARK_2D106, &EDIFFIQA_TINY, &HSEMOTION_B0];

/// Download size of all of `EXTRA`.
pub fn extra_total_bytes() -> u64 {
    EXTRA.iter().map(|f| f.size.unwrap_or(0)).sum()
}
