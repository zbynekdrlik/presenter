//! One request of the server: where it is, what it asks, what it answers.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde::de::DeserializeOwned;
use serde::ser::Error as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    /// `GET` and `DELETE` ask in the address, the others in a JSON body.
    #[must_use]
    pub const fn asks_in_the_address(self) -> bool {
        matches!(self, Self::Get | Self::Delete)
    }
}

/// What can travel between the server and a page.
pub trait Wire: Serialize + DeserializeOwned + Send + 'static {}

impl<T: Serialize + DeserializeOwned + Send + 'static> Wire for T {}

/// One request, written with [`endpoints!`](crate::endpoints).
pub trait Endpoint: Copy + Send + Sync + 'static {
    const METHOD: Method;
    /// With the names of its variable parts: `/bible/study/places/{id}`.
    const PATH: &'static str;
    /// The variable parts of the path, in their order: `()`, one value or a tuple.
    type At: Wire;
    /// The query of a `GET` or `DELETE`, the JSON body of the others; `()` = nothing.
    type Ask: Wire;
    /// The JSON of a success; `()` = an empty 204.
    type Answer: Wire;
}

/// What a request asks that sends one file: a form (`multipart/form-data`) with
/// the file in its field [`OneFile::FIELD`], and no JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneFile;

impl OneFile {
    pub const FIELD: &'static str = "file";
}

/// The body of every refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// A sentence for the person at the page; [`FAULT`] when something broke.
    #[serde(default)]
    pub message: String,
    /// For who writes a program that asks: what was wrong with the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Something broke in the server; what it was is in its log.
pub const FAULT: &str = "server má problém";

/// What stays as it is in a part of an address (RFC 3986, unreserved).
const KEPT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// The address of `E` for these values, its query included.
///
/// # Errors
/// When a value has no text form (a list in a query), or `at` does not have as
/// many values as the path has variable parts: a mistake in the contract.
pub fn address<E: Endpoint>(at: &E::At, ask: &E::Ask) -> Result<String, serde_json::Error> {
    let ask = if E::METHOD.asks_in_the_address() {
        serde_json::to_value(ask)?
    } else {
        Value::Null
    };
    address_of(E::PATH, serde_json::to_value(at)?, ask)
}

fn address_of(pattern: &str, at: Value, ask: Value) -> Result<String, serde_json::Error> {
    let mut address = path(pattern, at)?;
    for (index, (name, value)) in fields(ask)?.iter().enumerate() {
        address.push(if index == 0 { '?' } else { '&' });
        address.push_str(name);
        address.push('=');
        address.push_str(value);
    }
    Ok(address)
}

fn path(pattern: &str, at: Value) -> Result<String, serde_json::Error> {
    let values = match at {
        Value::Null => Vec::new(),
        Value::Array(values) => values,
        one => vec![one],
    };
    let mut values = values.iter();
    let mut parts = Vec::new();
    for part in pattern.split('/') {
        parts.push(if part.starts_with('{') {
            let value = values.next().and_then(text);
            value.ok_or_else(|| {
                serde_json::Error::custom(format!("{pattern}: no value for {part}"))
            })?
        } else {
            part.to_string()
        });
    }
    if values.next().is_some() {
        return Err(serde_json::Error::custom(format!(
            "{pattern}: a value too many"
        )));
    }
    Ok(parts.join("/"))
}

/// The fields that have a value; one that is `None` is left out.
fn fields(ask: Value) -> Result<Vec<(String, String)>, serde_json::Error> {
    let fields = match ask {
        Value::Null => return Ok(Vec::new()),
        Value::Object(fields) => fields,
        _ => return Err(serde_json::Error::custom("a query is a struct")),
    };
    fields
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(name, value)| match text(&value) {
            Some(value) => Ok((name, value)),
            None => Err(serde_json::Error::custom(format!(
                "{name} has no text form"
            ))),
        })
        .collect()
}

fn text(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null | Value::Array(_) | Value::Object(_) => return None,
    };
    Some(utf8_percent_encode(&text, KEPT).to_string())
}

/// The requests of one area, a line each, and `ALL` of them for the tests:
///
/// ```
/// presenter_api::endpoints! {
///     /// One word of the dictionary.
///     Lexicon = Get "/lexicon/{number}" (at: String) => String;
///     /// Everything about a word, in one translation.
///     Rename = Put "/lexicon/{number}" (at: String, ask: String);
/// }
/// ```
#[macro_export]
macro_rules! endpoints {
    ($( $(#[$about:meta])* $name:ident = $method:ident $path:literal ($($parts:tt)*) $(=> $answer:ty)?; )+) => {
        $(
            $(#[$about])*
            #[derive(Debug, Clone, Copy)]
            pub struct $name;

            impl $crate::Endpoint for $name {
                const METHOD: $crate::Method = $crate::Method::$method;
                const PATH: &'static str = $path;
                type At = $crate::endpoints!(@at $($parts)*);
                type Ask = $crate::endpoints!(@ask $($parts)*);
                type Answer = $crate::endpoints!(@answer $($answer)?);
            }
        )+

        /// Every request of this area.
        pub const ALL: &[($crate::Method, &str)] = &[$(($crate::Method::$method, $path)),+];
    };
    (@at at: $at:ty $(, ask: $ask:ty)?) => { $at };
    (@at $(ask: $ask:ty)?) => { () };
    (@ask $(at: $at:ty,)? ask: $ask:ty) => { $ask };
    (@ask $(at: $at:ty)?) => { () };
    (@answer $answer:ty) => { $answer };
    (@answer) => { () };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize)]
    pub struct Search {
        text: String,
        page: Option<u32>,
        exact: bool,
    }

    crate::endpoints! {
        All = Get "/words" () => Vec<String>;
        Find = Get "/words/{language}/find" (at: String, ask: Search) => Vec<String>;
        Move = Put "/words/{id}/to/{place}" (at: (i64, u16), ask: Search);
        Wrong = Get "/words/{id}" ();
    }

    fn search(page: Option<u32>) -> Search {
        Search {
            text: "a & b/č".to_string(),
            page,
            exact: true,
        }
    }

    #[test]
    fn an_address_carries_its_parts_and_its_question() {
        assert_eq!(address::<All>(&(), &()).unwrap(), "/words");
        assert_eq!(
            address::<Find>(&"s k".to_string(), &search(Some(2))).unwrap(),
            "/words/s%20k/find?exact=true&page=2&text=a%20%26%20b%2F%C4%8D"
        );
        assert_eq!(
            address::<Find>(&"sk".to_string(), &search(None)).unwrap(),
            "/words/sk/find?exact=true&text=a%20%26%20b%2F%C4%8D"
        );
    }

    #[test]
    fn a_write_asks_in_its_body() {
        assert_eq!(
            address::<Move>(&(7, 2), &search(None)).unwrap(),
            "/words/7/to/2"
        );
    }

    #[test]
    fn a_path_without_its_value_is_an_error() {
        let error = address::<Wrong>(&(), &()).unwrap_err().to_string();
        assert!(error.contains("no value for {id}"), "{error}");
        let error = path("/words", Value::from("sk")).unwrap_err().to_string();
        assert!(error.contains("a value too many"), "{error}");
    }

    #[test]
    fn an_area_knows_all_its_requests() {
        assert_eq!(ALL.len(), 4);
        assert_eq!(ALL[2], (Method::Put, "/words/{id}/to/{place}"));
    }
}
