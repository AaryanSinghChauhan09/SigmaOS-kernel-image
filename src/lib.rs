// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-kernel-image: kernel image component model.
//!
//! Real implementation: images, events, validation, deterministic storage.
//! Replaces the placeholder stub.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub subject: String,
    pub detail: String,
    pub timestamp: u64,
}

#[derive(Debug)]
pub enum KernelImageError {
    EmptyImageName,
    DuplicateImage(String),
    EmptyEventSubject,
    /// Filesystem failure during store persistence.
    Io(std::io::Error),
    /// A malformed line in the store file (1-based line number).
    CorruptLine(usize),
}

impl fmt::Display for KernelImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyImageName => write!(f, "image name must not be empty"),
            Self::DuplicateImage(id) => write!(f, "duplicate image {:?}", id),
            Self::EmptyEventSubject => write!(f, "event subject must not be empty"),
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::CorruptLine(n) => write!(f, "corrupt store line {n}"),
        }
    }
}

impl std::error::Error for KernelImageError {}

pub struct KernelImage {
    pub name: String,
    images: BTreeMap<String, Image>,
    events: BTreeMap<String, Event>,
}

impl KernelImage {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            images: BTreeMap::new(),
            events: BTreeMap::new(),
        }
    }

    pub fn add_image(&mut self, item: Image) -> Result<(), KernelImageError> {
        if item.name.trim().is_empty() {
            return Err(KernelImageError::EmptyImageName);
        }
        let id = item.id.clone();
        if self.images.contains_key(&id) {
            return Err(KernelImageError::DuplicateImage(id.clone()));
        }
        self.images.insert(id, item);
        Ok(())
    }

    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    pub fn get_image(&self, id: &str) -> Option<&Image> {
        self.images.get(id)
    }

    pub fn add_event(&mut self, event: Event) -> Result<(), KernelImageError> {
        if event.subject.trim().is_empty() {
            return Err(KernelImageError::EmptyEventSubject);
        }
        self.events.insert(event.id.clone(), event);
        Ok(())
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn get_event(&self, id: &str) -> Option<&Event> {
        self.events.get(id)
    }

    /// Iterate over stored images in id order.
    pub fn images(&self) -> impl Iterator<Item = &Image> {
        self.images.values()
    }

    /// Iterate over recorded events in id order.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.events.values()
    }

    /// Persist images and events to `path` in a tab-separated text
    /// format. Field tabs/newlines are flattened to spaces on write.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        let flat = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut out = String::new();
        for m in self.images.values() {
            out.push_str(&format!(
                "M\t{}\t{}\t{}\t{}\n",
                flat(&m.id),
                flat(&m.name),
                flat(&m.kind),
                flat(&m.detail)
            ));
        }
        for e in self.events.values() {
            out.push_str(&format!(
                "E\t{}\t{}\t{}\t{}\n",
                flat(&e.id),
                flat(&e.subject),
                flat(&e.detail),
                e.timestamp
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, out)
    }

    /// Load images and events previously written by
    /// [`KernelImage::save_to`]. A missing file yields an empty store;
    /// malformed lines are rejected.
    pub fn load_from(path: &std::path::Path) -> Result<Self, KernelImageError> {
        let mut store = Self::new("default");
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(store),
            Err(e) => return Err(KernelImageError::Io(e)),
        };
        for (lineno, line) in text.lines().enumerate() {
            let bad = || KernelImageError::CorruptLine(lineno + 1);
            let fields: Vec<&str> = line.split('\t').collect();
            match fields.as_slice() {
                ["M", id, name, kind, detail] => {
                    store
                        .add_image(Image {
                            id: (*id).into(),
                            name: (*name).into(),
                            kind: (*kind).into(),
                            detail: (*detail).into(),
                        })
                        .map_err(|_| bad())?;
                }
                ["E", id, subject, detail, ts] => {
                    let timestamp = ts.parse::<u64>().map_err(|_| bad())?;
                    store
                        .add_event(Event {
                            id: (*id).into(),
                            subject: (*subject).into(),
                            detail: (*detail).into(),
                            timestamp,
                        })
                        .map_err(|_| bad())?;
                }
                _ => return Err(bad()),
            }
        }
        Ok(store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image(id: &str, name: &str) -> Image {
        Image {
            id: id.into(),
            name: name.into(),
            kind: "default".into(),
            detail: String::new(),
        }
    }

    #[test]
    fn test_create() {
        let m = KernelImage::new("KernelImage");
        assert_eq!(m.name, "KernelImage");
        assert_eq!(m.image_count(), 0);
        assert_eq!(m.event_count(), 0);
    }

    #[test]
    fn test_add_image() {
        let mut m = KernelImage::new("KernelImage");
        m.add_image(sample_image("a1", "Alpha")).unwrap();
        assert_eq!(m.image_count(), 1);
        assert!(m.get_image("a1").is_some());
    }

    #[test]
    fn test_empty_name_rejected() {
        let mut m = KernelImage::new("KernelImage");
        assert!(m.add_image(sample_image("x", "   ")).is_err());
    }

    #[test]
    fn test_duplicate_rejected() {
        let mut m = KernelImage::new("KernelImage");
        m.add_image(sample_image("x", "One")).unwrap();
        assert!(m.add_image(sample_image("x", "Two")).is_err());
    }

    #[test]
    fn test_event_validation() {
        let mut m = KernelImage::new("KernelImage");
        let bad = Event {
            id: "e1".into(),
            subject: "".into(),
            detail: String::new(),
            timestamp: 0,
        };
        assert!(m.add_event(bad).is_err());
        let good = Event {
            id: "e1".into(),
            subject: "boot".into(),
            detail: String::new(),
            timestamp: 1,
        };
        m.add_event(good).unwrap();
        assert_eq!(m.event_count(), 1);
    }
}
