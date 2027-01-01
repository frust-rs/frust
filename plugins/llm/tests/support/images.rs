//! Synthetic pictures: flat shapes on white.

use frust_llm::ImageInput;

pub const WHITE: [u8; 3] = [255, 255, 255];
pub const BLACK: [u8; 3] = [0, 0, 0];
pub const RED: [u8; 3] = [220, 20, 20];
pub const GREEN: [u8; 3] = [20, 160, 40];
pub const BLUE: [u8; 3] = [20, 60, 220];

#[derive(Clone, Copy)]
pub enum Shape {
    Square,
    Circle,
}

/// A shape with its centre and its half width, in fractions of the picture's side.
pub type Figure = (Shape, [u8; 3], [f32; 2], f32);

/// An opaque square picture. Later figures cover earlier ones.
pub fn picture(side: u32, figures: &[Figure]) -> ImageInput {
    let mut rgba = Vec::with_capacity(side as usize * side as usize * 4);
    for row in 0..side {
        for column in 0..side {
            let at = [column, row].map(|pixel| (pixel as f32 + 0.5) / side as f32);
            let covers = |(shape, _, centre, half): &&Figure| {
                let [dx, dy] = [at[0] - centre[0], at[1] - centre[1]];
                match shape {
                    Shape::Square => dx.abs() <= *half && dy.abs() <= *half,
                    Shape::Circle => dx.hypot(dy) <= *half,
                }
            };
            let color = figures
                .iter()
                .rev()
                .find(covers)
                .map_or(WHITE, |figure| figure.1);
            rgba.extend([color[0], color[1], color[2], 255]);
        }
    }
    ImageInput {
        width: side,
        height: side,
        rgba,
    }
}

/// A red square on white with a black circle.
pub fn square_and_circle(side: u32) -> ImageInput {
    picture(
        side,
        &[
            (Shape::Square, RED, [0.36, 0.5], 0.28),
            (Shape::Circle, BLACK, [0.82, 0.5], 0.13),
        ],
    )
}
