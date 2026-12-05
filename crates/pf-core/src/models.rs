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
