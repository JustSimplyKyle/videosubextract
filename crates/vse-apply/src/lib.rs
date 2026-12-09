//! Method-chain helpers shared by the VideoSubExtract crates.
//!
//! This crate has no dependencies, so `vse-core` and `vse-ui` can both
//! re-export it without depending on each other.

/// Apply a closure to a value while preserving method-chain syntax.
pub trait Apply: Sized {
    fn apply<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}

impl<T> Apply for T {}

/// Apply a closure only when a condition holds, keeping the value otherwise.
pub trait ApplyConditional: Sized {
    #[must_use]
    fn apply_if(self, flag: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if flag { f(self) } else { self }
    }

    #[must_use]
    fn apply_if_some<T>(self, value: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match value {
            Some(value) => f(self, value),
            None => self,
        }
    }

    #[must_use]
    fn apply_if_ok<T, E>(self, result: Result<T, E>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match result {
            Ok(value) => f(self, value),
            Err(_) => self,
        }
    }

    #[must_use]
    fn apply_if_ok_ref<'a, T, E>(
        self,
        result: &'a Result<T, E>,
        f: impl FnOnce(Self, &'a T) -> Self,
    ) -> Self {
        match result {
            Ok(value) => f(self, value),
            Err(_) => self,
        }
    }

    #[must_use]
    fn apply_if_some_ref<'a, T>(
        self,
        option: &'a Option<T>,
        f: impl FnOnce(Self, &'a T) -> Self,
    ) -> Self {
        match option {
            Some(value) => f(self, value),
            None => self,
        }
    }
}

impl<T> ApplyConditional for T {}
