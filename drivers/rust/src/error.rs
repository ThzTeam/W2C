//! The error type reported to the web page.

use std::fmt;

/// An error returned to the page.
///
/// In JavaScript it becomes a rejected promise whose `err.type` is [`kind`]
/// and whose `err.message` is [`message`].
///
/// Any standard error converts into it with `?` (the kind is then the name of
/// the error type, for example `ParseIntError`). Build your own with
/// [`Error::new`].
///
/// [`kind`]: Error::kind
/// [`message`]: Error::message
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: String,
    message: String,
}

impl Error {
    /// An error with a custom kind, for example `Error::new("NotFound", "no such user")`.
    pub fn new(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            message: message.into(),
        }
    }

    /// An error of kind `"Error"` with only a message.
    pub fn msg(message: impl Into<String>) -> Self {
        Self::new("Error", message)
    }

    /// What the page sees in `err.type`.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// What the page sees in `err.message`.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}

// `Error` deliberately does not implement `std::error::Error`, which is what
// makes this blanket conversion possible (the same trick `anyhow` uses).
impl<E: std::error::Error> From<E> for Error {
    fn from(err: E) -> Self {
        Self::new(short_type_name::<E>(), err.to_string())
    }
}

/// `core::num::error::ParseIntError` becomes `ParseIntError`.
fn short_type_name<T>() -> &'static str {
    let full = std::any::type_name::<T>();
    let without_generics = full.split('<').next().unwrap_or(full);
    without_generics
        .rsplit("::")
        .next()
        .unwrap_or(without_generics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_error() {
        let err = Error::new("NotFound", "no such user");
        assert_eq!(err.kind(), "NotFound");
        assert_eq!(err.message(), "no such user");
        assert_eq!(err.to_string(), "NotFound: no such user");
    }

    #[test]
    fn msg_uses_the_generic_kind() {
        assert_eq!(Error::msg("boom").kind(), "Error");
    }

    #[test]
    fn std_errors_keep_their_type_name() {
        let err: Error = "x".parse::<i32>().unwrap_err().into();
        assert_eq!(err.kind(), "ParseIntError");
        assert_eq!(err.message(), "invalid digit found in string");
    }
}
