# Code and model licences

[All guides](../index.md)

The [MIT licence](https://github.com/foxy17/keepsake/blob/main/LICENSE) covers Keepsake's code. Downloaded model files have their own terms.

## Face recognition

Keepsake uses InsightFace models for face detection and matching. [InsightFace's published terms](https://github.com/deepinsight/insightface#license) restrict pretrained models to **non-commercial research**. A personal event does not automatically qualify as research. Check your intended use and obtain permission from the model provider if necessary.

Full mode downloads the models on first use. Gallery-only mode skips model loading. If you process photos on a different computer, the model terms still apply to that processing.

## Optional photo analysis

Turning on **Extra photo analysis** downloads three more models.

| Model | Purpose | Terms to check |
| --- | --- | --- |
| InsightFace 2d106det | Eye contours | InsightFace pretrained model terms |
| eDifFIQA(T) | Face quality | [OpenCV model licence](https://huggingface.co/opencv/face_image_quality_assessment_ediffiqa/blob/main/LICENSE) |
| HSEmotion EfficientNet-B0 | Expressions | The code and weights have different licensing considerations. See the project notices before use. |

## Included libraries

The Windows ZIP includes licence files for the HEIC decoder libraries. The Docker image uses Debian packages. See [third-party notices](https://github.com/foxy17/keepsake/blob/main/THIRD-PARTY-NOTICES.md) for model sources, versions and library details.
