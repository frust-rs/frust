//! Salient-subject segmentation: [`VisionModels::segment_subject`], and the plane as the model
//! produced it ([`VisionModels::segment_subject_raw`]).

use super::{VisionCancel, VisionModels};
use crate::catalog::VisionTask;
use crate::{OnnxError, Plane, RgbaView};

/// A model's output plane at the image's size with its values **not** rescaled, beside the range
/// the model produced. [`VisionModels::segment_subject_raw`] returns it, so an app can tell a
/// photo with a clear subject from one without.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct RawPlane {
    /// The model's output values, resized bilinearly to the image, one sample per pixel.
    pub plane: Plane,
    /// The smallest finite value of the model's output, taken at the model's size **before** the
    /// resize; 0 when it has no finite value. A resize samples between the model's values, so
    /// [`plane`](Self::plane) need not reach it.
    pub min: f32,
    /// The largest finite value of the model's output, taken as [`min`](Self::min) is. This is
    /// the number to test for "nothing found": choose the cut-off from your own photos.
    pub max: f32,
}

impl VisionModels {
    /// A soft mask of the image's main subject: one sample per pixel of `image`, 0 (background)
    /// to 1 (subject).
    ///
    /// The image is stretched to the model's input (320x320 for the catalog's U2-NetP), RGB with
    /// ImageNet mean and standard deviation; the model's first output is min-max normalised to
    /// 0..1 and resized bilinearly back to the image. An image with no distinct subject still
    /// spans 0..1, so threshold with care, or ask
    /// [`segment_subject_raw`](Self::segment_subject_raw) how strong the model's answer was.
    ///
    /// **Blocking**: loads the model on first use, then runs it on the calling thread. Fails with
    /// [`OnnxError::ModelMissing`] when the model is not in the store.
    pub fn segment_subject(&self, image: RgbaView<'_>) -> Result<Plane, OnnxError> {
        self.segment_subject_with(image, &VisionCancel::new())
    }

    /// [`segment_subject`](Self::segment_subject) that `cancel` can end early, as
    /// [`OnnxError::Cancelled`].
    pub fn segment_subject_with(
        &self,
        image: RgbaView<'_>,
        cancel: &VisionCancel,
    ) -> Result<Plane, OnnxError> {
        self.normalised_plane(VisionTask::Segmentation, image, cancel)
    }

    /// The subject plane of [`segment_subject`](Self::segment_subject) before it is rescaled.
    ///
    /// For the catalog's U2-NetP the values are a sigmoid's, within 0..1: a high
    /// [`max`](RawPlane::max) means the model saw a subject, a low one that it did not. A model
    /// installed with [`with_model`](Self::with_model) may have any other range.
    ///
    /// Rescaling every sample as `(v - min) / (max - min)` gives `segment_subject`'s mask, to
    /// within `f32` rounding (that one is rescaled before the resize, this after). Where
    /// `max == min` the mask is all zeros. A value of the model that is not finite is kept here
    /// and is zero in the mask.
    ///
    /// **Blocking**, and fails as `segment_subject` does.
    pub fn segment_subject_raw(&self, image: RgbaView<'_>) -> Result<RawPlane, OnnxError> {
        self.segment_subject_raw_with(image, &VisionCancel::new())
    }

    /// [`segment_subject_raw`](Self::segment_subject_raw) that `cancel` can end early, as
    /// [`OnnxError::Cancelled`].
    pub fn segment_subject_raw_with(
        &self,
        image: RgbaView<'_>,
        cancel: &VisionCancel,
    ) -> Result<RawPlane, OnnxError> {
        self.raw_plane(VisionTask::Segmentation, image, cancel)
    }
}
