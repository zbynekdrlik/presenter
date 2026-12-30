#![allow(clippy::cast_possible_truncation)]

use crate::id::PresentationId;
use crate::slide::{resolve_sequence, ResolvedSlide, Slide};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PresentationError {
    #[error("slide order must be unique; duplicate index {0}")]
    DuplicateOrder(u32),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Presentation {
    pub id: PresentationId,
    pub name: String,
    pub slides: Vec<Slide>,
    /// #555 cross-instance identity. `None` for app-created songs (a fresh v4 is
    /// assigned at persist time); `Some` when imported from a `.pro` file (its UUID).
    #[serde(default)]
    pub sync_id: Option<String>,
}

impl Presentation {
    pub fn new<T: Into<String>>(name: T, slides: Vec<Slide>) -> Result<Self, PresentationError> {
        let presentation = Self {
            id: PresentationId::new(),
            name: name.into(),
            slides,
            sync_id: None,
        };
        presentation.ensure_unique_orders()?;
        Ok(presentation)
    }

    pub fn with_id(mut self, id: PresentationId) -> Self {
        self.id = id;
        self
    }

    pub fn with_sync_id(mut self, sync_id: impl Into<String>) -> Self {
        self.sync_id = Some(sync_id.into());
        self
    }

    pub fn resolved_slides(&self) -> Vec<ResolvedSlide> {
        resolve_sequence(&self.slides)
    }

    fn ensure_unique_orders(&self) -> Result<(), PresentationError> {
        let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
        for slide in &self.slides {
            *counts.entry(slide.order).or_default() += 1;
        }
        if let Some((order, _count)) = counts.iter().find(|(_, count)| **count > 1) {
            return Err(PresentationError::DuplicateOrder(*order));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slide::{SlideContent, SlideGroup, SlideText};

    fn sample_slide(order: u32, group: Option<&str>) -> Slide {
        Slide::new(
            order,
            SlideContent::new(
                SlideText::new(format!("Slide {order}")).unwrap(),
                SlideText::new("Translation").unwrap(),
                SlideText::new("Stage").unwrap(),
                group.map(SlideGroup::new),
            ),
        )
    }

    #[test]
    fn duplicate_orders_are_rejected() {
        let slides = vec![sample_slide(0, None), sample_slide(0, Some("Verse"))];
        let err = Presentation::new("Duplicate", slides).unwrap_err();
        assert_eq!(err, PresentationError::DuplicateOrder(0));
    }

    #[test]
    fn resolved_slides_propagate_group() {
        let presentation = Presentation::new(
            "Group Test",
            vec![sample_slide(0, Some("Verse")), sample_slide(1, None)],
        )
        .unwrap();
        let resolved = presentation.resolved_slides();

        assert_eq!(
            resolved
                .iter()
                .map(|slide| slide.effective_group.as_ref().map(|g| g.name().to_string()))
                .collect::<Vec<_>>(),
            vec![Some("Verse".into()), Some("Verse".into())]
        );
    }
}
