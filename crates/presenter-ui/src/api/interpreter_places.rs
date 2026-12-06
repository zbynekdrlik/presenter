//! The guest's Bible places for the interpreter (#1042): `GET
//! /interpreter/places` on load and after every reconnect (live:
//! `LiveEvent::InterpreterPlaces`).
use super::{get_json, ApiError};
use presenter_core::listen::places::PlaceDto;

pub async fn list() -> Result<Vec<PlaceDto>, ApiError> {
    get_json("/interpreter/places").await
}
