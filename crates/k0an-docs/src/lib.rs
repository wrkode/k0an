//! Product documentation in a form k0an can search with no model and no network:
//! passages cut from the docs' own Markdown, each with the page it came from, and
//! a lexical index over them.
//!
//! The bundle format and the ranking are the k0rdent console's
//! (`services/console-bff/internal/docs`), so the two read the same bundles: a
//! gzipped JSON object `{product, version, license, source, passages: [{title,
//! section, url, text}]}` per product version, named `<product>-<version>.json.gz`.

pub mod build;
mod index;

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

pub use index::{Hit, Index, Product};

/// One stretch of documentation: a section of a page, or part of a long one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    /// The page's title.
    pub title: String,
    /// The heading the passage sits under, if not the page's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub section: String,
    /// Where a person can read it, down to the heading.
    pub url: String,
    pub text: String,
}

/// The documentation of one product at one version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub product: String,
    pub version: String,
    /// What the docs may be used under and where they came from: the licences
    /// these docs are published under ask for both to travel with the text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub passages: Vec<Passage>,
}

impl Bundle {
    /// The file name bundles are stored under.
    pub fn file_name(&self) -> String {
        format!("{}-{}.json.gz", self.product, self.version)
    }

    /// Saves the bundle as gzipped JSON.
    pub fn write(&self, path: &Path) -> anyhow::Result<()> {
        let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
        let mut zipped =
            flate2::write::GzEncoder::new(BufWriter::new(file), flate2::Compression::best());
        serde_json::to_writer(&mut zipped, self)?;
        zipped.finish()?.flush()?;
        Ok(())
    }

    /// Loads a bundle `write` saved, refusing a file that holds no documentation.
    pub fn read(path: &Path) -> anyhow::Result<Bundle> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let bundle: Bundle =
            serde_json::from_reader(flate2::read::GzDecoder::new(BufReader::new(file)))
                .with_context(|| format!("{} is not a docs bundle", path.display()))?;
        if bundle.product.is_empty() || bundle.passages.is_empty() {
            bail!("{} holds no documentation", path.display());
        }
        Ok(bundle)
    }
}

/// Reads every `*.json.gz` bundle in a directory, in name order.
pub fn read_dir(dir: &Path) -> anyhow::Result<Vec<Bundle>> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".json.gz"))
        .collect();
    paths.sort();
    paths.iter().map(|p| Bundle::read(p)).collect()
}
