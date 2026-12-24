//! k0an-docs: makes the documentation bundles k0an searches, and tries
//! questions against them.
//!
//!   k0an-docs build --manifest docs-sources.yaml --out DIR [--only PRODUCT] [--checkouts DIR]
//!   k0an-docs ask --bundles DIR [--product P] QUESTION...
//!   k0an-docs list --bundles DIR

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, bail};
use k0an_docs::build::{Source, notice, read_manifest};
use k0an_docs::{Bundle, Index, read_dir};

fn flag(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    args.remove(at);
    (at < args.len()).then(|| args.remove(at))
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => {
            args.remove(0);
            build(&mut args)
        }
        Some("ask") => {
            args.remove(0);
            ask(&mut args)
        }
        Some("list") => {
            args.remove(0);
            list(&mut args)
        }
        Some("--version") => {
            println!("k0an-docs {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!(
                "usage:\n  k0an-docs build --manifest FILE --out DIR [--only PRODUCT] [--checkouts DIR]\n  k0an-docs ask --bundles DIR [--product P] QUESTION...\n  k0an-docs list --bundles DIR"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("k0an-docs: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn build(args: &mut Vec<String>) -> anyhow::Result<()> {
    let manifest = flag(args, "--manifest").context("--manifest is required")?;
    let out = PathBuf::from(flag(args, "--out").context("--out is required")?);
    let only = flag(args, "--only");
    let manifest = read_manifest(Path::new(&manifest))?;
    let given = flag(args, "--checkouts");
    let temporary = given.is_none();
    let checkouts = given
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("k0an-docs-{}", std::process::id())));
    std::fs::create_dir_all(&out)?;
    std::fs::create_dir_all(&checkouts)?;
    let mut built = Vec::new();
    for source in &manifest.sources {
        if only.as_deref().is_some_and(|o| o != source.product) {
            continue;
        }
        let bundle = make(source, &checkouts)
            .with_context(|| format!("{} {}", source.product, source.version))?;
        bundle.write(&out.join(source.file_name()))?;
        println!(
            "{}: {} passages of {} {}",
            source.file_name(),
            bundle.passages.len(),
            bundle.product,
            bundle.version
        );
        built.push(bundle);
    }
    if temporary {
        let _ = std::fs::remove_dir_all(&checkouts);
    }
    if built.is_empty() {
        bail!(
            "the manifest lists no product {:?}",
            only.unwrap_or_default()
        );
    }
    std::fs::write(out.join("NOTICE"), notice(&built))?;
    Ok(())
}

fn make(source: &Source, checkouts: &Path) -> anyhow::Result<Bundle> {
    if !source.index.is_empty() {
        let raw = download(&source.index)?;
        return source.build_index(&raw);
    }
    let dir = checkouts.join(format!("{}-{}", source.product, source.version));
    fetch(&source.repository, &source.commit, &dir)?;
    source.build(&dir)
}

/// Reads a published file, such as a site's search index.
fn download(url: &str) -> anyhow::Result<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .user_agent(concat!("k0an-docs/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let response = client.get(url).send()?;
    if !response.status().is_success() {
        bail!("{url} answered {}", response.status());
    }
    let bytes = response.bytes()?;
    if bytes.len() > 64 << 20 {
        bail!("{url} is larger than 64 MiB");
    }
    Ok(bytes.to_vec())
}

/// Brings one commit of a repository into a directory, without its history.
fn fetch(repository: &str, commit: &str, dir: &Path) -> anyhow::Result<()> {
    if dir.join(".git").is_dir() {
        let head = Command::new("git")
            .args(["-C", &dir.to_string_lossy(), "rev-parse", "HEAD"])
            .output()?;
        if String::from_utf8_lossy(&head.stdout).trim() == commit {
            return Ok(());
        }
    }
    let d = dir.to_string_lossy().to_string();
    for step in [
        vec!["init", "--quiet", &d],
        vec![
            "-C", &d, "fetch", "--quiet", "--depth", "1", repository, commit,
        ],
        vec!["-C", &d, "checkout", "--quiet", "--force", "FETCH_HEAD"],
    ] {
        let out = Command::new("git").args(&step).output()?;
        if !out.status.success() {
            bail!(
                "git {}: {}",
                step.iter()
                    .find(|s| ["init", "fetch", "checkout"].contains(s))
                    .unwrap_or(&"?"),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
    }
    Ok(())
}

fn ask(args: &mut Vec<String>) -> anyhow::Result<()> {
    let dir = flag(args, "--bundles").unwrap_or_else(|| "/opt/k0an/docs".into());
    let product = flag(args, "--product");
    let question = args.join(" ");
    if question.trim().is_empty() {
        bail!("give a question");
    }
    let index = Index::new(read_dir(Path::new(&dir))?);
    for hit in index.search(&question, product.as_deref(), &HashMap::new(), 5) {
        println!(
            "{:5.1}  {} {}  {} > {}\n       {}",
            hit.score,
            hit.product,
            hit.version,
            hit.passage.title,
            hit.passage.section,
            hit.passage.url
        );
    }
    Ok(())
}

fn list(args: &mut Vec<String>) -> anyhow::Result<()> {
    let dir = flag(args, "--bundles").unwrap_or_else(|| "/opt/k0an/docs".into());
    let index = Index::new(read_dir(Path::new(&dir))?);
    for p in index.products() {
        println!(
            "{} {}: {} passages ({})",
            p.name, p.version, p.passages, p.license
        );
    }
    Ok(())
}
