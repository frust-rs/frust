//! What a context holds: text tokens and images in order, with their token and position counts.

/// One evaluated unit. Two are equal when they put the same content into a context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    Token(i32),
    /// One encoded image, or one slice of an image that the model takes in slices. Slices share
    /// the id: behind an equal prefix, the next one with that id is the same slice.
    Image {
        id: String,
        tokens: usize,
        /// Fewer than `tokens` in a model with two-dimensional positions.
        positions: usize,
    },
}

impl Piece {
    fn tokens(&self) -> usize {
        match self {
            Piece::Token(_) => 1,
            Piece::Image { tokens, .. } => *tokens,
        }
    }

    pub(crate) fn positions(&self) -> usize {
        match self {
            Piece::Token(_) => 1,
            Piece::Image { positions, .. } => *positions,
        }
    }
}

/// Pieces from position 0.
#[derive(Debug, Default)]
pub(crate) struct Sequence {
    pieces: Vec<Piece>,
    tokens: usize,
    positions: usize,
}

impl Sequence {
    pub(crate) fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Context cells in use.
    pub(crate) fn tokens(&self) -> usize {
        self.tokens
    }

    /// The position after the last piece.
    pub(crate) fn positions(&self) -> usize {
        self.positions
    }

    pub(crate) fn push(&mut self, piece: Piece) {
        self.tokens += piece.tokens();
        self.positions += piece.positions();
        self.pieces.push(piece);
    }

    pub(crate) fn extend_tokens(&mut self, tokens: &[i32]) {
        self.pieces
            .extend(tokens.iter().map(|&token| Piece::Token(token)));
        self.tokens += tokens.len();
        self.positions += tokens.len();
    }

    /// Keeps the first `length` pieces.
    pub(crate) fn truncate(&mut self, length: usize) {
        for piece in self.pieces.drain(length.min(self.pieces.len())..) {
            self.tokens -= piece.tokens();
            self.positions -= piece.positions();
        }
    }

    /// The number of leading pieces both share.
    pub(crate) fn common_prefix(&self, other: &Self) -> usize {
        self.pieces
            .iter()
            .zip(&other.pieces)
            .take_while(|(a, b)| a == b)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(id: &str) -> Piece {
        Piece::Image {
            id: id.to_owned(),
            tokens: 64,
            positions: 8,
        }
    }

    fn sequence(pieces: &[Piece]) -> Sequence {
        let mut sequence = Sequence::default();
        pieces
            .iter()
            .cloned()
            .for_each(|piece| sequence.push(piece));
        sequence
    }

    #[test]
    fn counts_follow_the_pieces() {
        let mut sequence = sequence(&[Piece::Token(1), image("a"), Piece::Token(2)]);
        sequence.extend_tokens(&[3, 4]);
        assert_eq!((sequence.tokens(), sequence.positions()), (68, 12));
        sequence.truncate(1);
        assert_eq!((sequence.tokens(), sequence.positions()), (1, 1));
        sequence.truncate(5);
        assert_eq!(sequence.pieces(), [Piece::Token(1)]);
    }

    #[test]
    fn a_prefix_ends_at_the_first_different_token_or_image() {
        let first = sequence(&[Piece::Token(1), image("a"), Piece::Token(2)]);
        for (other, shared) in [
            (vec![Piece::Token(1), image("a"), Piece::Token(3)], 2),
            (vec![Piece::Token(1), image("b"), Piece::Token(2)], 1),
            (vec![Piece::Token(1), Piece::Token(2)], 1),
            (vec![image("a")], 0),
            (vec![], 0),
        ] {
            assert_eq!(first.common_prefix(&sequence(&other)), shared);
        }
    }
}
