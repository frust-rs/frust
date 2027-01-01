//! The auxiliary images a photo file carries beside its main image (depth, disparity, mattes):
//! the public types of [`PhotoLibrary::auxiliary_images`](crate::PhotoLibrary::auxiliary_images)
//! and [`PhotoLibrary::auxiliary_images_in_file`](crate::PhotoLibrary::auxiliary_images_in_file),
//! and their platform-independent half. The Apple reader is `apple_auxiliary`.

use std::fmt;

/// The largest plane copied out of a file and returned: 128 MiB of samples
/// (`bytes_per_row * height`). A larger one is reported in [`AuxiliaryImages::skipped`] as
/// [`SkipReason::TooLarge`].
///
/// This bounds what this crate copies and returns, not what the platform uses to decode the file:
/// ImageIO has already decoded a plane into its own memory, at its full size, before the size can
/// be checked. The metadata text ([`AuxiliaryImage::metadata_xmp`]) is not counted.
pub const MAX_PLANE_BYTES: usize = 128 * 1024 * 1024;

/// The most plane samples one call returns, all of [`AuxiliaryImages::images`] together:
/// 256 MiB. A plane that would take the total past it is reported in
/// [`AuxiliaryImages::skipped`] as [`SkipReason::TooLarge`]; planes after it are still returned
/// when they fit. It bounds the same thing as [`MAX_PLANE_BYTES`], and no more.
pub const MAX_TOTAL_PLANE_BYTES: usize = 256 * 1024 * 1024;

/// What one file's auxiliary images came to, returned by
/// [`PhotoLibrary::auxiliary_images`](crate::PhotoLibrary::auxiliary_images) and
/// [`PhotoLibrary::auxiliary_images_in_file`](crate::PhotoLibrary::auxiliary_images_in_file).
///
/// Both lists empty means the file carries none of the kinds this crate reads. A non-empty
/// `skipped` means planes were present and are not returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuxiliaryImages {
    /// The planes read.
    pub images: Vec<AuxiliaryImage>,
    /// The planes the file carries that could not be returned.
    pub skipped: Vec<SkippedAuxiliary>,
}

/// A plane the file carries that is not among the returned images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkippedAuxiliary {
    /// Which plane it is.
    pub kind: AuxiliaryKind,
    /// Why it is not returned.
    pub reason: SkipReason,
}

/// Why a plane is not returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// The plane is in a sample layout this crate does not return (see [`AuxiliaryFormat`]).
    UnsupportedFormat,
    /// The plane cannot be read as described: its description or its samples are missing, or they
    /// do not agree with each other. It also covers a plane whose buffer could not be allocated.
    Malformed,
    /// The plane is over [`MAX_PLANE_BYTES`], or would take the call past
    /// [`MAX_TOTAL_PLANE_BYTES`].
    TooLarge,
}

/// Which auxiliary image a plane is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AuxiliaryKind {
    /// A disparity map: one over distance, in the units the plane's metadata gives.
    Disparity,
    /// A depth map: distance, in the units the plane's metadata gives.
    Depth,
    /// The portrait effects matte: how much of each sample belongs to the subject.
    PortraitMatte,
    /// A semantic segmentation matte.
    SemanticMatte(SemanticMatteKind),
}

/// What a semantic segmentation matte picks out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SemanticMatteKind {
    /// Hair.
    Hair,
    /// Skin.
    Skin,
    /// Teeth.
    Teeth,
    /// Glasses.
    Glasses,
    /// Sky.
    Sky,
}

/// The sample layout of [`AuxiliaryImage::data`], as the file holds it: one channel per sample,
/// never converted. Multi-byte samples are little-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AuxiliaryFormat {
    /// One 8-bit unsigned integer per sample.
    Uint8,
    /// One IEEE 754 binary16 (half) float per sample.
    Float16,
    /// One IEEE 754 binary32 float per sample.
    Float32,
}

impl AuxiliaryFormat {
    /// The bytes one sample takes.
    pub fn bytes_per_sample(self) -> usize {
        match self {
            Self::Uint8 => 1,
            Self::Float16 => 2,
            Self::Float32 => 4,
        }
    }

    /// The layout of a Core Video pixel format four-character code, or `None` for a code this
    /// crate does not return.
    #[cfg_attr(not(any(target_os = "ios", target_os = "macos")), allow(dead_code))]
    pub(crate) fn from_pixel_format(code: u32) -> Option<Self> {
        // `CVPixelBuffer.h`: OneComponent8; OneComponent16Half, DisparityFloat16 and
        // DepthFloat16; OneComponent32Float, DisparityFloat32 and DepthFloat32.
        match &code.to_be_bytes() {
            b"L008" => Some(Self::Uint8),
            b"L00h" | b"hdis" | b"hdep" => Some(Self::Float16),
            b"L00f" | b"fdis" | b"fdep" => Some(Self::Float32),
            _ => None,
        }
    }
}

/// One auxiliary image of a photo, returned by
/// [`PhotoLibrary::auxiliary_images`](crate::PhotoLibrary::auxiliary_images) and
/// [`PhotoLibrary::auxiliary_images_in_file`](crate::PhotoLibrary::auxiliary_images_in_file).
///
/// The plane is returned at its stored size, which is smaller than the photo's, and in its stored
/// orientation: the unrotated sensor orientation the main image is stored in too. Nothing is
/// rendered, upsampled, rotated or converted.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuxiliaryImage {
    /// Which plane this is.
    pub kind: AuxiliaryKind,
    /// Width in samples, as stored.
    pub width: u32,
    /// Height in samples, as stored.
    pub height: u32,
    /// Bytes from the start of one row to the start of the next; at least
    /// `width * format.bytes_per_sample()`, and possibly more (row padding).
    pub bytes_per_row: usize,
    /// The sample layout of `data`.
    pub format: AuxiliaryFormat,
    /// The samples, row by row from the top of the stored image: `bytes_per_row * height` bytes.
    pub data: Vec<u8>,
    /// The main image's EXIF orientation, `1..=8` (`1` when the file records none). Apply it to
    /// the plane as to the main image to show either upright.
    pub orientation: u8,
    /// The plane's metadata serialised as XMP text, when the file has any. It carries what an app
    /// may need to interpret the samples, such as camera calibration and depth accuracy.
    pub metadata_xmp: Option<String>,
}

impl AuxiliaryImage {
    /// An image, or `None` when the parts do not describe one: a zero size, rows too short for
    /// `width` samples, or `data` that is not `bytes_per_row * height` long.
    #[cfg_attr(not(any(target_os = "ios", target_os = "macos")), allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        kind: AuxiliaryKind,
        width: u32,
        height: u32,
        bytes_per_row: usize,
        format: AuxiliaryFormat,
        data: Vec<u8>,
        orientation: u8,
        metadata_xmp: Option<String>,
    ) -> Option<Self> {
        let row = usize::try_from(width)
            .ok()?
            .checked_mul(format.bytes_per_sample())?;
        let len = bytes_per_row.checked_mul(usize::try_from(height).ok()?)?;
        (width > 0 && height > 0 && bytes_per_row >= row && data.len() == len).then_some(Self {
            kind,
            width,
            height,
            bytes_per_row,
            format,
            data,
            orientation,
            metadata_xmp,
        })
    }
}

/// The samples and the metadata text are reported by length, not printed.
impl fmt::Debug for AuxiliaryImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuxiliaryImage")
            .field("kind", &self.kind)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes_per_row", &self.bytes_per_row)
            .field("format", &self.format)
            .field("data_len", &self.data.len())
            .field("orientation", &self.orientation)
            .field(
                "metadata_xmp_len",
                &self.metadata_xmp.as_ref().map(String::len),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(bytes: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*bytes)
    }

    #[test]
    fn each_known_pixel_format_maps_to_its_layout() {
        use AuxiliaryFormat::{Float16, Float32, Uint8};
        for (bytes, format) in [
            (b"L008", Uint8),
            (b"L00h", Float16),
            (b"hdis", Float16),
            (b"hdep", Float16),
            (b"L00f", Float32),
            (b"fdis", Float32),
            (b"fdep", Float32),
        ] {
            assert_eq!(
                AuxiliaryFormat::from_pixel_format(code(bytes)),
                Some(format),
                "{}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn an_unknown_pixel_format_maps_to_nothing() {
        for unknown in [0, code(b"BGRA"), code(b"420f"), code(b"L016"), u32::MAX] {
            assert_eq!(AuxiliaryFormat::from_pixel_format(unknown), None);
        }
    }

    fn image(
        width: u32,
        height: u32,
        bytes_per_row: usize,
        format: AuxiliaryFormat,
        len: usize,
    ) -> Option<AuxiliaryImage> {
        AuxiliaryImage::new(
            AuxiliaryKind::Depth,
            width,
            height,
            bytes_per_row,
            format,
            vec![0; len],
            1,
            None,
        )
    }

    #[test]
    fn data_is_exactly_bytes_per_row_times_height() {
        use AuxiliaryFormat::{Float16, Float32, Uint8};
        let tight = image(4, 3, 8, Float16, 24).expect("a tight plane");
        assert_eq!(
            tight.data.len(),
            tight.bytes_per_row * tight.height as usize
        );
        // Padded rows are kept as stored.
        assert!(image(3, 2, 64, Uint8, 128).is_some());

        assert_eq!(image(4, 3, 8, Float16, 23), None, "short");
        assert_eq!(image(4, 3, 8, Float16, 25), None, "long");
        assert_eq!(image(4, 3, 8, Float32, 24), None, "rows too short");
        assert_eq!(image(0, 3, 8, Uint8, 24), None);
        assert_eq!(image(4, 0, 8, Uint8, 0), None);
        assert_eq!(image(4, 3, usize::MAX, Uint8, 24), None, "overflow");
    }

    #[test]
    fn debug_prints_lengths_not_contents() {
        let mut plane = image(2, 1, 2, AuxiliaryFormat::Uint8, 2).unwrap();
        plane.metadata_xmp = Some("calibration".to_owned());
        let printed = format!("{plane:?}");
        assert!(printed.contains("data_len: 2"), "{printed}");
        assert!(printed.contains("metadata_xmp_len: Some(11)"), "{printed}");
        assert!(!printed.contains("calibration"), "{printed}");
    }

    // Targets without ImageIO.
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    #[test]
    fn a_file_is_unsupported_without_imageio() {
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images_in_file(
                std::path::Path::new("a.heic"),
                &crate::MetadataOptions::new()
            ),
            Err(crate::PhotoError::Unsupported)
        );
    }

    // As for `decode_file`, whose precheck runs before the platform arm.
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    #[test]
    fn a_cancelled_token_wins_over_unsupported() {
        let token = crate::CancelToken::new();
        token.cancel();
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images_in_file(
                std::path::Path::new("a.heic"),
                &crate::MetadataOptions::new().cancel(token)
            ),
            Err(crate::PhotoError::Cancelled)
        );
    }

    #[cfg(feature = "library")]
    #[test]
    fn a_cancelled_token_stops_the_asset_read_before_the_platform() {
        let token = crate::CancelToken::new();
        token.cancel();
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images(
                &crate::AssetId::from_raw("a"),
                &crate::MetadataOptions::new().cancel(token)
            ),
            Err(crate::PhotoError::Cancelled)
        );
    }

    // Desktop and web have no photo library.
    #[cfg(all(
        feature = "library",
        not(any(target_os = "android", target_os = "ios"))
    ))]
    #[test]
    fn an_asset_is_unsupported_without_a_library() {
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images(
                &crate::AssetId::from_raw("a"),
                &crate::MetadataOptions::new()
            ),
            Err(crate::PhotoError::Unsupported)
        );
    }

    #[cfg(not(feature = "library"))]
    #[test]
    fn the_asset_read_is_feature_gated() {
        assert_eq!(
            crate::PhotoLibrary::auxiliary_images(
                &crate::AssetId::from_raw("a"),
                &crate::MetadataOptions::new()
            ),
            Err(crate::PhotoError::FeatureDisabled { feature: "library" })
        );
    }
}
