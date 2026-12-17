//! Turns ordinary Rust functions into JSON handlers.
//!
//! [`Handler`] and [`TryHandler`] are implemented for every function or closure
//! with up to eight arguments whose argument types implement `Deserialize` and
//! whose result implements `Serialize`. The page sends the arguments as a JSON
//! array, and they are decoded in order.

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use crate::error::Error;

/// A type-erased exposed function: JSON arguments in, JSON result out.
pub(crate) type BoxedHandler = Box<dyn Fn(Vec<Value>) -> Result<Value, Error> + Send + Sync>;

/// A function that always produces a value, for [`Driver::expose`].
///
/// [`Driver::expose`]: crate::Driver::expose
pub trait Handler<Args>: Send + Sync + 'static {
    #[doc(hidden)]
    fn invoke(&self, params: Vec<Value>) -> Result<Value, Error>;
}

/// A function that can fail, for [`Driver::expose_try`]. It returns a `Result`
/// whose error converts into [`Error`].
///
/// [`Driver::expose_try`]: crate::Driver::expose_try
pub trait TryHandler<Args>: Send + Sync + 'static {
    #[doc(hidden)]
    fn invoke(&self, params: Vec<Value>) -> Result<Value, Error>;
}

fn check_arity(params: &[Value], expected: usize) -> Result<(), Error> {
    if params.len() == expected {
        Ok(())
    } else {
        Err(Error::new(
            "TypeError",
            format!("expected {expected} argument(s), got {}", params.len()),
        ))
    }
}

fn decode<T: DeserializeOwned>(position: usize, value: Value) -> Result<T, Error> {
    serde_json::from_value(value)
        .map_err(|err| Error::new("TypeError", format!("argument {position}: {err}")))
}

fn encode<T: Serialize>(value: T) -> Result<Value, Error> {
    serde_json::to_value(value).map_err(|err| Error::new("SerializationError", err.to_string()))
}

macro_rules! impl_handlers {
    ($($arg:ident),*) => {
        #[allow(non_snake_case, unused_mut, unused_variables, unused_assignments)]
        impl<F, R, $($arg),*> Handler<($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> R + Send + Sync + 'static,
            R: Serialize,
            $($arg: DeserializeOwned,)*
        {
            fn invoke(&self, params: Vec<Value>) -> Result<Value, Error> {
                let names: &[&str] = &[$(stringify!($arg)),*];
                check_arity(&params, names.len())?;
                let mut position = 0;
                let mut values = params.into_iter();
                $(
                    position += 1;
                    let $arg: $arg = decode(position, values.next().unwrap_or(Value::Null))?;
                )*
                encode(self($($arg),*))
            }
        }

        #[allow(non_snake_case, unused_mut, unused_variables, unused_assignments)]
        impl<F, T, E, $($arg),*> TryHandler<($($arg,)*)> for F
        where
            F: Fn($($arg),*) -> Result<T, E> + Send + Sync + 'static,
            T: Serialize,
            E: Into<Error>,
            $($arg: DeserializeOwned,)*
        {
            fn invoke(&self, params: Vec<Value>) -> Result<Value, Error> {
                let names: &[&str] = &[$(stringify!($arg)),*];
                check_arity(&params, names.len())?;
                let mut position = 0;
                let mut values = params.into_iter();
                $(
                    position += 1;
                    let $arg: $arg = decode(position, values.next().unwrap_or(Value::Null))?;
                )*
                encode(self($($arg),*).map_err(Into::into)?)
            }
        }
    };
}

impl_handlers!();
impl_handlers!(A1);
impl_handlers!(A1, A2);
impl_handlers!(A1, A2, A3);
impl_handlers!(A1, A2, A3, A4);
impl_handlers!(A1, A2, A3, A4, A5);
impl_handlers!(A1, A2, A3, A4, A5, A6);
impl_handlers!(A1, A2, A3, A4, A5, A6, A7);
impl_handlers!(A1, A2, A3, A4, A5, A6, A7, A8);
