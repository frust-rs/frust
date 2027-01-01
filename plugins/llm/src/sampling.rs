//! Sampling parameters and their validation.

use crate::LlmError;

/// How the next token is picked. Every field is checked when a request starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Sampling {
    /// `0` picks the most likely token every time, and then only the penalties apply.
    pub temperature: f32,
    /// Keep the `top_k` most likely tokens; `0` keeps all.
    pub top_k: u32,
    /// Keep the most likely tokens up to this total probability, in `(0, 1]`; `1` keeps all.
    pub top_p: f32,
    /// Drop tokens less likely than this fraction of the most likely one, in `[0, 1]`; `0` drops
    /// none.
    pub min_p: f32,
    /// How many recent generated tokens the penalties look at; `0` turns them off. Prompt tokens
    /// are not penalised.
    pub penalty_last_n: u32,
    /// Above `0`; `1` is off.
    pub repeat_penalty: f32,
    /// `0` is off.
    pub frequency_penalty: f32,
    /// `0` is off.
    pub presence_penalty: f32,
    /// The random seed. A seed repeats a text only when the prompt is also evaluated in the same
    /// batches: a different reused prefix splits it elsewhere, and the rounding can then change a
    /// close pick, even at temperature `0`.
    pub seed: u32,
}

impl Default for Sampling {
    fn default() -> Self {
        Self {
            temperature: 0.8,
            top_k: 40,
            top_p: 0.95,
            min_p: 0.05,
            penalty_last_n: 64,
            repeat_penalty: 1.0,
            frequency_penalty: 0.0,
            presence_penalty: 0.0,
            seed: 0,
        }
    }
}

impl Sampling {
    /// The most likely token every time.
    pub fn greedy() -> Self {
        Self {
            temperature: 0.0,
            ..Self::default()
        }
    }

    /// Checks every parameter's range.
    pub fn validate(&self) -> Result<(), LlmError> {
        let check = |ok: bool, parameter, reason| {
            if ok {
                Ok(())
            } else {
                Err(LlmError::InvalidSampling { parameter, reason })
            }
        };
        let count = |value: u32| i32::try_from(value).is_ok();
        check(
            self.temperature.is_finite() && self.temperature >= 0.0,
            "temperature",
            "must be 0 or more",
        )?;
        check(count(self.top_k), "top_k", "is too large")?;
        check(
            self.top_p > 0.0 && self.top_p <= 1.0,
            "top_p",
            "must be above 0 and at most 1",
        )?;
        check(
            (0.0..=1.0).contains(&self.min_p),
            "min_p",
            "must be between 0 and 1",
        )?;
        check(count(self.penalty_last_n), "penalty_last_n", "is too large")?;
        check(
            self.repeat_penalty.is_finite() && self.repeat_penalty > 0.0,
            "repeat_penalty",
            "must be above 0",
        )?;
        check(
            self.frequency_penalty.is_finite(),
            "frequency_penalty",
            "must be finite",
        )?;
        check(
            self.presence_penalty.is_finite(),
            "presence_penalty",
            "must be finite",
        )?;
        // llama.cpp reads this value as "pick a random seed".
        check(self.seed != u32::MAX, "seed", "must be below 4294967295")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(change: impl FnOnce(&mut Sampling)) -> &'static str {
        let mut sampling = Sampling::default();
        change(&mut sampling);
        match sampling.validate() {
            Err(LlmError::InvalidSampling { parameter, .. }) => parameter,
            other => panic!("expected a rejection, got {other:?}"),
        }
    }

    #[test]
    fn defaults_and_greedy_are_valid() {
        assert_eq!(Sampling::default().validate(), Ok(()));
        assert_eq!(Sampling::greedy().validate(), Ok(()));
    }

    #[test]
    fn each_out_of_range_parameter_is_named() {
        assert_eq!(rejected(|s| s.temperature = -0.1), "temperature");
        assert_eq!(rejected(|s| s.temperature = f32::NAN), "temperature");
        assert_eq!(rejected(|s| s.top_k = u32::MAX), "top_k");
        assert_eq!(rejected(|s| s.top_p = 0.0), "top_p");
        assert_eq!(rejected(|s| s.top_p = f32::NAN), "top_p");
        assert_eq!(rejected(|s| s.min_p = 1.1), "min_p");
        assert_eq!(rejected(|s| s.penalty_last_n = u32::MAX), "penalty_last_n");
        assert_eq!(rejected(|s| s.repeat_penalty = 0.0), "repeat_penalty");
        assert_eq!(
            rejected(|s| s.frequency_penalty = f32::INFINITY),
            "frequency_penalty"
        );
        assert_eq!(
            rejected(|s| s.presence_penalty = f32::NAN),
            "presence_penalty"
        );
        assert_eq!(rejected(|s| s.seed = u32::MAX), "seed");
    }
}
