//! Images in a prompt: the public input type and its conversion for the vision encoder.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::LlmError;

/// Put this where an image belongs in a prompt's text; the nth marker stands for the nth image of
/// [`Request::images`](crate::Request::images). Remove it from untrusted text.
pub const IMAGE_MARKER: &str = "<__image__>";

/// The longest side of an image. It bounds the buffers the preprocessing allocates.
const MAX_SIDE: u32 = 16_384;

/// An image in memory.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageInput {
    pub width: u32,
    pub height: u32,
    /// Rows from the top, four bytes per pixel: red, green, blue and straight (not premultiplied)
    /// alpha. Exactly `width * height * 4` bytes.
    ///
    /// Vision models take no alpha, so the image is composited on white first.
    pub rgba: Vec<u8>,
}

/// Leaves the pixels out.
impl fmt::Debug for ImageInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImageInput")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// An image ready for the encoder.
pub(crate) struct RgbImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Three bytes per pixel; the length always matches the size.
    pub(crate) rgb: Vec<u8>,
    /// A hash of the size and the pixels. Equal images have equal ids.
    pub(crate) id: String,
}

impl RgbImage {
    pub(crate) fn new(image: &ImageInput) -> Result<Self, LlmError> {
        let (width, height) = (image.width, image.height);
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(LlmError::Image(format!(
                "{width} by {height} pixels; a side must be from 1 to {MAX_SIDE}"
            )));
        }
        let expected = width as usize * height as usize * 4;
        if image.rgba.len() != expected {
            return Err(LlmError::Image(format!(
                "{width} by {height} pixels need {expected} bytes, not {}",
                image.rgba.len()
            )));
        }
        let rgb = on_white(&image.rgba);
        let mut hasher = Sha256::new();
        hasher.update(width.to_le_bytes());
        hasher.update(height.to_le_bytes());
        hasher.update(&rgb);
        Ok(Self {
            width,
            height,
            rgb,
            id: format!("{:x}", hasher.finalize()),
        })
    }
}

/// Composites RGBA pixels on white and drops the alpha.
fn on_white(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| {
            let alpha = u32::from(pixel[3]);
            [pixel[0], pixel[1], pixel[2]].map(|channel| {
                ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, rgba: &[u8]) -> ImageInput {
        ImageInput {
            width,
            height,
            rgba: rgba.to_vec(),
        }
    }

    #[test]
    fn transparency_turns_white() {
        let pixels = [10, 20, 30, 255, 10, 20, 30, 0, 0, 0, 0, 128];
        assert_eq!(
            on_white(&pixels),
            [10, 20, 30, 255, 255, 255, 127, 127, 127]
        );
    }

    #[test]
    fn the_id_covers_the_pixels_and_the_size() {
        let id = |image: &ImageInput| RgbImage::new(image).expect("a valid image").id;
        let wide = image(2, 1, &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(id(&wide), id(&wide.clone()));
        assert_ne!(id(&wide), id(&image(1, 2, &wide.rgba)));
        assert_ne!(id(&wide), id(&image(2, 1, &[1, 2, 3, 255, 4, 5, 7, 255])));
    }

    #[test]
    fn a_wrong_size_is_an_error() {
        for bad in [
            image(0, 1, &[]),
            image(2, 2, &[0; 12]),
            image(MAX_SIDE + 1, 1, &[]),
        ] {
            assert!(matches!(RgbImage::new(&bad), Err(LlmError::Image(_))));
        }
    }

    #[test]
    fn debug_output_leaves_the_pixels_out() {
        let text = format!("{:?}", image(1, 1, &[7; 4]));
        assert_eq!(text, "ImageInput { width: 1, height: 1, .. }");
    }
}
