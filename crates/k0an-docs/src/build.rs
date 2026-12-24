//! Making bundles: from a directory of Markdown (MkDocs or mdBook), or from a
//! published MkDocs site's search index for docs whose source is not public.
//! Ported from the k0rdent console's builder so the two make the same passages.

use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use crate::{Bundle, Passage};

/// About as much as fits one idea and still leaves room for several passages in
/// an answer.
pub const MAX_PASSAGE: usize = 1800;

pub const STYLE_MKDOCS: &str = "mkdocs";
pub const STYLE_MDBOOK: &str = "mdbook";

/// What a directory of Markdown is the documentation of.
#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    pub product: String,
    pub version: String,
    pub license: String,
    pub source: String,
    /// Where the docs are published, such as https://docs.example.test/.
    pub base_url: String,
    /// Values for the placeholders some docs are written with, such as
    /// `{{{ extra.productName }}}`, by the dotted path between the braces.
    pub vars: serde_json::Map<String, Value>,
    /// Leave out files whose path under the directory matches one of these
    /// patterns, where `*` stands for anything.
    pub exclude: Vec<String>,
    /// `mkdocs` (a directory per page, the default) or `mdbook` (a `.html` file).
    pub style: String,
}

fn re(p: &str) -> Regex {
    Regex::new(p).expect("builder pattern")
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,3})\s+(.+?)\s*#*\s*$"));
// A placeholder may end in a filter, such as "| ljust(8)", which only pads the value.
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| re(r"\{\{\{?\s*([A-Za-z_][A-Za-z0-9_.]*)\s*(?:\|[^{}]*)?\}?\}\}"));
static EXPRESSION: LazyLock<Regex> = LazyLock::new(|| re(r"\{\{\{([^{}]*)\}\}\}"));
static QUOTED: LazyLock<Regex> = LazyLock::new(|| re(r#"["']([^"']+)["']"#));
static FIRST_NAME: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z_][A-Za-z0-9_]*"));
static DIRECTIVE: LazyLock<Regex> = LazyLock::new(|| re(r"\{\{#/?([a-z-]+)\s*([^}]*)\}\}"));
static COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?s)<!--.*?-->"));
static NOT_SLUG: LazyLock<Regex> = LazyLock::new(|| re(r"[^A-Za-z0-9_\- ]+"));
static FRONT_TITLE: LazyLock<Regex> = LazyLock::new(|| re(r#"(?m)^title:\s*["']?(.+?)["']?\s*$"#));

/// Replaces each placeholder by its value. One in three braces with no value is
/// left as its last name; one in two braces with no value is left as it is,
/// because docs show Helm and Go templates in the same two braces.
pub fn fill(text: &str, vars: &serde_json::Map<String, Value>) -> String {
    let text = PLACEHOLDER.replace_all(text, |c: &regex::Captures| {
        let found = &c[0];
        let mut path: Vec<&str> = c[1].split('.').collect();
        if path[0] == "extra" && path.len() > 1 {
            path.remove(0);
        }
        let unfilled = if found.starts_with("{{{") {
            path[path.len() - 1].to_string()
        } else {
            found.to_string()
        };
        let mut value = vars.get(path[0]);
        for key in &path[1..] {
            value = value.and_then(|v| v.get(key));
        }
        match value {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => unfilled,
        }
    });
    // What is left in three braces is worked out when the site is built. It is
    // left as the most telling thing in it: the value of the name it starts
    // from, else a quoted value, else that name.
    EXPRESSION
        .replace_all(&text, |c: &regex::Captures| {
            let inside = &c[1];
            let name = FIRST_NAME.find(inside).map(|m| m.as_str()).unwrap_or("");
            if let Some(Value::String(v)) = vars.get(name)
                && !v.is_empty()
            {
                return v.clone();
            }
            if let Some(q) = QUOTED.captures(inside) {
                return q[1].to_string();
            }
            name.to_string()
        })
        .into_owned()
}

/// Takes out what an mdBook pulls in or lays out when it is built. A tab keeps
/// its name, as a line of its own.
fn without_directives(text: &str) -> String {
    DIRECTIVE
        .replace_all(text, |c: &regex::Captures| {
            let found = &c[0];
            if &c[1] == "tab" && !found.starts_with("{{#/") && !c[2].trim().is_empty() {
                format!("{}:", c[2].trim())
            } else {
                String::new()
            }
        })
        .into_owned()
}

/// The anchor a docs site gives a heading.
pub fn slug(text: &str) -> String {
    NOT_SLUG
        .replace_all(text, "")
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

/// Where a Markdown file is published.
pub fn page_url(base: &str, file: &str, style: &str) -> String {
    let mut page = file.replace('\\', "/");
    if let Some(p) = page.strip_suffix(".md") {
        page = p.to_string();
    }
    // A directory's README is its front page, as its index is.
    if page == "README" || page.ends_with("/README") {
        page = format!("{}index", &page[..page.len() - "README".len()]);
    }
    let base = base.trim_end_matches('/');
    if style == STYLE_MDBOOK {
        return format!("{base}/{page}.html");
    }
    let page = if page == "index" {
        String::new()
    } else if let Some(dir) = page.strip_suffix("/index") {
        format!("{dir}/")
    } else {
        format!("{page}/")
    };
    format!("{base}/{page}")
}

/// Cuts text too long for one passage at blank lines, never inside code.
pub fn split(text: &str) -> Vec<String> {
    if text.len() <= MAX_PASSAGE {
        return vec![text.to_string()];
    }
    let (mut parts, mut current, mut fenced) = (Vec::new(), String::new(), false);
    for block in text.split("\n\n") {
        if !current.is_empty() && !fenced && current.len() + block.len() > MAX_PASSAGE {
            parts.push(current.trim().to_string());
            current.clear();
        }
        current.push_str(block);
        current.push_str("\n\n");
        if block.matches("```").count() % 2 == 1 {
            fenced = !fenced;
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

/// Cuts any part still over the size of a passage at a space before it, for
/// text with no blank lines in it, such as a table a site index flattened.
fn bounded(parts: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for mut part in parts {
        while part.len() > MAX_PASSAGE {
            let mut limit = MAX_PASSAGE;
            while !part.is_char_boundary(limit) {
                limit -= 1;
            }
            let mut cut = part[..limit].rfind([' ', '\n']).unwrap_or(0);
            if cut < MAX_PASSAGE / 2 {
                cut = limit;
            }
            out.push(part[..cut].trim().to_string());
            part = part[cut..].trim().to_string();
        }
        if !part.is_empty() {
            out.push(part);
        }
    }
    out
}

/// Cuts one page into passages at its headings.
pub fn passages_of(markdown: &str, url: &str) -> Vec<Passage> {
    let (mut title, mut section, mut anchor) = (String::new(), String::new(), String::new());
    let mut markdown = markdown;
    if let Some(rest) = markdown.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---")
    {
        if let Some(t) = FRONT_TITLE.captures(&rest[..end]) {
            title = t[1].to_string();
        }
        markdown = rest.get(end + 4..).unwrap_or("");
    }
    let mut passages: Vec<Passage> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let mut fenced = false;
    let flush = |body: &mut Vec<&str>,
                 passages: &mut Vec<Passage>,
                 title: &str,
                 section: &str,
                 anchor: &str| {
        let text = body.join("\n").trim().to_string();
        body.clear();
        if text.is_empty() {
            return;
        }
        for part in split(&text) {
            let at = if anchor.is_empty() {
                url.to_string()
            } else {
                format!("{url}#{anchor}")
            };
            passages.push(Passage {
                title: title.to_string(),
                section: section.to_string(),
                url: at,
                text: part,
            });
        }
    };
    for line in markdown.split('\n') {
        if line.trim().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && let Some(h) = HEADING.captures(line) {
            flush(&mut body, &mut passages, &title, &section, &anchor);
            if h[1].len() == 1 && title.is_empty() {
                title = h[2].to_string();
                section.clear();
                anchor.clear();
                continue;
            }
            section = h[2].to_string();
            anchor = slug(&h[2]);
            continue;
        }
        body.push(line);
    }
    flush(&mut body, &mut passages, &title, &section, &anchor);
    for p in &mut passages {
        if p.title.is_empty() {
            p.title = title.clone();
        }
    }
    passages
}

/// Whether a path matches one of the patterns, where `*` stands for anything.
fn excluded(path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        let pattern = format!("^{}$", regex::escape(p).replace(r"\*", ".*"));
        Regex::new(&pattern).is_ok_and(|r| r.is_match(path))
    })
}

fn markdown_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            markdown_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
    Ok(())
}

/// Reads every Markdown file under a directory into a bundle.
pub fn build(dir: &Path, options: &BuildOptions) -> anyhow::Result<Bundle> {
    if options.product.is_empty() || options.version.is_empty() || options.base_url.is_empty() {
        bail!("a bundle needs a product, a version and the address the docs are published at");
    }
    let mut files = Vec::new();
    markdown_files(dir, &mut files).with_context(|| format!("reading {}", dir.display()))?;
    // In name order, so the same docs always make the same bundle.
    files.sort();
    let mut bundle = Bundle {
        product: options.product.clone(),
        version: options.version.clone(),
        license: options.license.clone(),
        source: options.source.clone(),
        passages: Vec::new(),
    };
    for path in files {
        let relative = path
            .strip_prefix(dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if excluded(&relative, &options.exclude) {
            continue;
        }
        if options.style == STYLE_MDBOOK && path.file_name().is_some_and(|n| n == "SUMMARY.md") {
            // A book's table of contents: links and nothing to read.
            continue;
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut text = COMMENT.replace_all(&raw, "").into_owned();
        if options.style == STYLE_MDBOOK {
            text = without_directives(&text);
        }
        let url = page_url(&options.base_url, &relative, &options.style);
        bundle
            .passages
            .extend(passages_of(&fill(&text, &options.vars), &url));
    }
    if bundle.passages.is_empty() {
        bail!(
            "no Markdown with any text was found under {}",
            dir.display()
        );
    }
    Ok(bundle)
}

/// Reads what a MkDocs site says of itself: where it is published and the values
/// its pages' placeholders stand for. Only those two parts of the file are read;
/// the rest may hold tags a YAML reader cannot.
pub fn mkdocs(path: &Path) -> anyhow::Result<(String, serde_json::Map<String, Value>)> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let top_level = re(r"(?m)^[A-Za-z_]\w*:");
    let built_value = re(r"(?m)^(\s*[\w.-]+:\s*)!!python\S*.*$");
    let (mut site_url, mut vars) = (String::new(), serde_json::Map::new());
    for key in ["site_url", "extra"] {
        let Some(start) = re(&format!(r"(?m)^{key}:")).find(&text) else {
            continue;
        };
        let end = top_level
            .find(&text[start.end()..])
            .map(|m| start.end() + m.start())
            .unwrap_or(text.len());
        let section = built_value.replace_all(&text[start.start()..end], r#"${1}"""#);
        let parsed: Value = serde_yaml::from_str(&section)
            .with_context(|| format!("{key} in {}", path.display()))?;
        match key {
            "site_url" => site_url = parsed[key].as_str().unwrap_or("").to_string(),
            _ => {
                if let Some(m) = parsed[key].as_object() {
                    vars = m.clone();
                }
            }
        }
    }
    Ok((site_url, vars))
}

/// Where one product's documentation comes from and how to make a bundle of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub product: String,
    pub version: String,
    /// The repository git fetches the docs from, and the one commit they are
    /// taken at, so the same manifest always makes the same bundles.
    #[serde(default)]
    pub repository: String,
    #[serde(default)]
    pub commit: String,
    /// In place of a repository: a published MkDocs site's search index, and
    /// the checksum of the index the bundle was made from.
    #[serde(default)]
    pub index: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub mkdocs: String,
    #[serde(default)]
    pub style: String,
    pub url: String,
    pub license: String,
    #[serde(default)]
    pub vars: HashMap<String, String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// The documentation to make bundles of.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub sources: Vec<Source>,
}

fn local(path: &str) -> bool {
    !path.starts_with('/') && !path.split('/').any(|p| p == "..")
}

/// Reads a manifest and refuses one a bundle could not be made from.
pub fn read_manifest(path: &Path) -> anyhow::Result<Manifest> {
    let raw =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let manifest: Manifest =
        serde_yaml::from_str(&raw).with_context(|| format!("{}", path.display()))?;
    let p = path.display();
    if manifest.sources.is_empty() {
        bail!("{p}: no sources");
    }
    let product_name = re(r"^[a-z0-9][a-z0-9-]*$");
    let full_commit = re(r"^[0-9a-f]{40}$");
    let sha = re(r"^[0-9a-f]{64}$");
    let mut seen = std::collections::HashSet::new();
    for s in &manifest.sources {
        let name = format!("{} {}", s.product, s.version);
        if !product_name.is_match(&s.product) {
            bail!(
                "{p}: product {:?} must be lowercase letters, numbers and hyphens",
                s.product
            );
        }
        if s.version.is_empty() || s.version.contains(['/', '\\', ' ']) {
            bail!(
                "{p}: {}: a version is needed, without spaces or slashes",
                s.product
            );
        }
        if !seen.insert(name.clone()) {
            bail!("{p}: {name} is listed twice");
        }
        if !s.index.is_empty() {
            if !s.repository.is_empty() || !s.commit.is_empty() {
                bail!("{p}: {name}: give a repository and commit, or an index, not both");
            }
            if !s.index.starts_with("https://") || !sha.is_match(&s.sha256) {
                bail!(
                    "{p}: {name}: an index needs an https address and the sha256 of the index the bundle is made from"
                );
            }
        } else {
            if !s.repository.starts_with("https://") {
                bail!("{p}: {name}: repository must be an https address");
            }
            if !full_commit.is_match(&s.commit) {
                bail!(
                    "{p}: {name}: commit must be a full commit id, not a branch or a tag, which can move"
                );
            }
        }
        if !s.url.starts_with("https://") {
            bail!("{p}: {name}: url must be an https address");
        }
        if s.license.is_empty() {
            bail!("{p}: {name}: a licence is needed");
        }
        if !s.style.is_empty() && s.style != STYLE_MKDOCS && s.style != STYLE_MDBOOK {
            bail!(
                "{p}: {name}: style {:?} is neither mkdocs nor mdbook",
                s.style
            );
        }
        if !local(&s.dir) || !local(&s.mkdocs) {
            bail!("{p}: {name}: dir and mkdocs must be paths inside the repository");
        }
    }
    Ok(manifest)
}

impl Source {
    pub fn file_name(&self) -> String {
        format!("{}-{}.json.gz", self.product, self.version)
    }

    /// Makes the source's bundle from a checkout of its repository.
    pub fn build(&self, checkout: &Path) -> anyhow::Result<Bundle> {
        let mut options = BuildOptions {
            product: self.product.clone(),
            version: self.version.clone(),
            license: self.license.clone(),
            base_url: self.url.clone(),
            style: self.style.clone(),
            exclude: self.exclude.clone(),
            source: format!(
                "{}@{}",
                self.repository
                    .trim_start_matches("https://")
                    .trim_end_matches(".git"),
                self.commit
            ),
            vars: serde_json::Map::new(),
        };
        if !self.mkdocs.is_empty() {
            options.vars = mkdocs(&checkout.join(&self.mkdocs))?.1;
        }
        // What the manifest gives wins over what the site's own file says.
        for (k, v) in &self.vars {
            options.vars.insert(k.clone(), Value::String(v.clone()));
        }
        build(&checkout.join(&self.dir), &options)
    }

    /// Makes the source's bundle from its site's search index, refusing one that
    /// is not the index the manifest names by its checksum.
    pub fn build_index(&self, raw: &[u8]) -> anyhow::Result<Bundle> {
        let got = sha256(raw);
        if got != self.sha256 {
            bail!(
                "{} {}: the index at {} has changed: its sha256 is {got}, the manifest says {}. Check the new index and put its sha256 in the manifest",
                self.product,
                self.version,
                self.index,
                self.sha256
            );
        }
        from_site_index(
            raw,
            &BuildOptions {
                product: self.product.clone(),
                version: self.version.clone(),
                license: self.license.clone(),
                base_url: self.url.clone(),
                exclude: self.exclude.clone(),
                source: format!("{} sha256:{}", self.index, self.sha256),
                ..Default::default()
            },
        )
    }
}

/// A file's checksum as the manifest records it.
pub fn sha256(raw: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What each bundle was made from and what it may be used under. It goes
/// wherever the bundles go.
pub fn notice(bundles: &[Bundle]) -> String {
    let mut sorted: Vec<&Bundle> = bundles.iter().collect();
    sorted.sort_by_key(|b| format!("{}{}", b.product, b.version));
    let mut out = String::from(
        "The documentation in this directory was taken from the projects below and cut into passages.\nEach is the work of its own authors, used under the licence named.\n",
    );
    for b in sorted {
        out.push_str(&format!(
            "\n{} {}\n  Source:  {}\n  Licence: {}\n",
            b.product, b.version, b.source, b.license
        ));
    }
    out
}

/// Makes a bundle from a published MkDocs site's own search index: one passage
/// per section, as the site cuts its pages.
pub fn from_site_index(raw: &[u8], options: &BuildOptions) -> anyhow::Result<Bundle> {
    #[derive(Deserialize)]
    struct Doc {
        location: String,
        title: String,
        text: String,
    }
    #[derive(Deserialize)]
    struct SiteIndex {
        docs: Vec<Doc>,
    }
    let index: SiteIndex = serde_json::from_slice(raw).context("not a search index")?;
    let base = format!("{}/", options.base_url.trim_end_matches('/'));
    let titles: HashMap<&str, &str> = index
        .docs
        .iter()
        .filter(|d| !d.location.contains('#'))
        .map(|d| (d.location.as_str(), d.title.as_str()))
        .collect();
    let mut bundle = Bundle {
        product: options.product.clone(),
        version: options.version.clone(),
        license: options.license.clone(),
        source: options.source.clone(),
        passages: Vec::new(),
    };
    for d in &index.docs {
        let (page, anchor) = d.location.split_once('#').unwrap_or((&d.location, ""));
        if excluded(page, &options.exclude) {
            continue;
        }
        let text = plain_text(&d.text).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let mut title = titles.get(page).copied().unwrap_or("").to_string();
        let section = if anchor.is_empty() {
            String::new()
        } else {
            d.title.clone()
        };
        if title.is_empty() {
            title = d.title.clone();
        }
        for part in bounded(split(&text)) {
            bundle.passages.push(Passage {
                title: title.clone(),
                section: section.clone(),
                url: format!("{base}{}", d.location),
                text: part,
            });
        }
    }
    if bundle.passages.is_empty() {
        bail!(
            "{} {}: the index holds nothing to read",
            options.product,
            options.version
        );
    }
    Ok(bundle)
}

const BLOCKS: &[&str] = &[
    "p",
    "div",
    "li",
    "pre",
    "br",
    "tr",
    "table",
    "ul",
    "ol",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "dt",
    "dd",
];

fn decode_entity(name: &str) -> Option<String> {
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "rarr" => '→',
        "larr" => '←',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => n.parse().ok()?,
            };
            return char::from_u32(code).map(String::from);
        }
    };
    Some(c.to_string())
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').map(|e| e + 1);
        match end
            .filter(|e| *e <= 10)
            .and_then(|e| decode_entity(&rest[1..e]).map(|s| (s, e)))
        {
            Some((s, e)) => {
                out.push_str(&s);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Reads HTML as text: entities decoded, tags dropped, a list item started with
/// a dash, a code block kept as a fenced block so passages are not cut in it.
pub fn plain_text(fragment: &str) -> String {
    let mut out = String::new();
    let mut in_pre = false;
    let mut rest = fragment;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            out.push_str(&decode(rest));
            break;
        };
        out.push_str(&decode(&rest[..lt]));
        rest = &rest[lt..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map(|e| &after[e + 3..]).unwrap_or("");
            continue;
        }
        let Some(gt) = rest.find('>') else {
            out.push_str(&decode(rest));
            break;
        };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            out.push('<');
            out.push_str(tag);
            out.push('>');
            continue;
        }
        if closing {
            match name.as_str() {
                "pre" => {
                    in_pre = false;
                    out.push_str("\n```\n\n");
                }
                "code" if !in_pre => out.push('`'),
                _ => {}
            }
            continue;
        }
        match name.as_str() {
            "pre" => {
                in_pre = true;
                out.push_str("\n\n```\n");
            }
            "li" => out.push_str("\n- "),
            "td" | "th" => out.push_str(" | "),
            "code" if !in_pre => out.push('`'),
            n if BLOCKS.contains(&n) && !in_pre => out.push_str("\n\n"),
            _ => {}
        }
    }
    collapse(&out)
}

/// Keeps at most one blank line between blocks, and runs of spaces to one
/// outside code blocks.
fn collapse(text: &str) -> String {
    let (mut lines, mut blank, mut fenced): (Vec<String>, bool, bool) = (Vec::new(), false, false);
    for line in text.split('\n') {
        if line.trim().starts_with("```") {
            fenced = !fenced;
        }
        let line = if fenced {
            // Inside a code block the indentation is the meaning, as in YAML.
            line.trim_end_matches([' ', '\t']).to_string()
        } else {
            line.replace('\u{a0}', " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        if line.trim().is_empty() {
            if !blank && !lines.is_empty() {
                lines.push(String::new());
            }
            blank = true;
            continue;
        }
        lines.push(line);
        blank = false;
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GUIDE: &str = "# Installing {{{ extra.kui.name }}}\n\nBefore you start, read the requirements.\n\n<!-- kui-hidden-note -->\n\n## Set the widget count\n\nSet `widgetCount` to at least {{{ kui.minimum }}}.\n\n```yaml\n# Not a heading\nwidgetCount: 3\n```\n\n### Why three?\n\nFewer than three widgets cannot agree. {{{ kui.unknown }}} is not filled in. Helm shows {{ .Values.x }}.\n";

    fn write(dir: &Path, name: &str, content: &str) {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    fn sample() -> Bundle {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "guide/install.md", GUIDE);
        write(
            dir.path(),
            "guide/index.md",
            "---\ntitle: \"Kui guides\"\n---\n\nStart with the install guide.\n",
        );
        write(dir.path(), "index.md", "# Kui\n\nWelcome.\n");
        write(dir.path(), "notes.txt", "not documentation");
        let vars = json!({"kui": {"name": "Kui Engine", "minimum": 3}});
        build(
            dir.path(),
            &BuildOptions {
                product: "kui".into(),
                version: "1.2.3".into(),
                base_url: "https://docs.kui.example.test/".into(),
                vars: vars.as_object().unwrap().clone(),
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn find<'a>(b: &'a Bundle, section: &str) -> &'a Passage {
        b.passages
            .iter()
            .find(|p| p.section == section && p.title.ends_with("Kui Engine"))
            .unwrap_or_else(|| panic!("no passage under {section:?}: {:#?}", b.passages))
    }

    #[test]
    fn cuts_pages_at_headings_and_says_where_each_is() {
        let b = sample();
        let top = find(&b, "");
        assert_eq!(top.title, "Installing Kui Engine");
        assert_eq!(top.url, "https://docs.kui.example.test/guide/install/");
        assert!(!top.text.contains("kui-hidden-note"));
        let count = find(&b, "Set the widget count");
        assert_eq!(
            count.url,
            "https://docs.kui.example.test/guide/install/#set-the-widget-count"
        );
        assert!(count.text.contains("at least 3"));
        assert!(count.text.contains("# Not a heading"));
        let why = find(&b, "Why three?");
        assert!(why.text.contains("unknown is not filled in"));
        assert!(why.text.contains("{{ .Values.x }}"));
    }

    #[test]
    fn index_pages_get_their_directory_and_front_matter_title() {
        let b = sample();
        let guides = b.passages.iter().find(|p| p.title == "Kui guides").unwrap();
        assert_eq!(guides.url, "https://docs.kui.example.test/guide/");
        let home = b.passages.iter().find(|p| p.title == "Kui").unwrap();
        assert_eq!(home.url, "https://docs.kui.example.test/");
    }

    #[test]
    fn long_sections_are_cut_between_paragraphs_never_inside_code() {
        let para = "word ".repeat(200);
        let code = format!("```\n{}\n\n{}\n```", "x ".repeat(500), "y ".repeat(500));
        let text = format!("{para}\n\n{para}\n\n{code}\n\n{para}");
        let parts = split(&text);
        assert!(parts.len() >= 3);
        assert!(parts.iter().all(|p| p.matches("```").count() % 2 == 0));
    }

    #[test]
    fn a_bundle_reads_back_as_written() {
        let b = sample();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(b.file_name());
        b.write(&path).unwrap();
        assert_eq!(Bundle::read(&path).unwrap(), b);
        assert_eq!(crate::read_dir(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn mkdocs_reads_the_address_and_values_only() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "mkdocs.yml",
            "site_name: Kui\nsite_url: https://docs.kui.example.test/\nnav:\n  - !!python/name:odd.tag\nextra:\n  kui:\n    name: Kui Engine\n  built: !!python/name:material.extensions.emoji\nplugins: [search]\n",
        );
        let (url, vars) = mkdocs(&dir.path().join("mkdocs.yml")).unwrap();
        assert_eq!(url, "https://docs.kui.example.test/");
        assert_eq!(vars["kui"]["name"], "Kui Engine");
        assert_eq!(vars["built"], "");
    }

    #[test]
    fn a_book_keeps_tab_names_and_drops_includes() {
        let text =
            "{{#tabs }}\n{{#tab name:\"AWS\" }}\nDo this.\n{{#/tab }}\n{{#include ../x.md}}\n";
        let out = without_directives(text);
        assert!(out.contains("name:\"AWS\":"));
        assert!(!out.contains("include"));
        assert_eq!(
            page_url("https://b.test", "user/quick-start.md", STYLE_MDBOOK),
            "https://b.test/user/quick-start.html"
        );
        assert_eq!(
            page_url("https://b.test", "dev/README.md", STYLE_MDBOOK),
            "https://b.test/dev/index.html"
        );
    }

    #[test]
    fn excludes_what_it_is_told_to() {
        assert!(excluded(
            "resource-reference/x.md",
            &["resource-reference/*".into()]
        ));
        assert!(!excluded("guide/x.md", &["resource-reference/*".into()]));
    }

    #[test]
    fn a_site_index_is_read_into_passages_with_code_kept() {
        let raw = json!({"docs": [
            {"location": "install/", "title": "Install", "text": "<p>Run the installer &amp; wait.</p>"},
            {"location": "install/#config", "title": "Configure", "text": "<p>Set <code>replicas</code>:</p><pre><code>spec:\n  replicas: 3\n</code></pre><ul><li>one</li><li>two</li></ul>"},
            {"location": "empty/", "title": "Empty", "text": ""}
        ]}).to_string();
        let b = from_site_index(
            raw.as_bytes(),
            &BuildOptions {
                product: "mke".into(),
                version: "4.2.2".into(),
                base_url: "https://docs.example.test/mke4/".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(b.passages.len(), 2);
        let cfg = &b.passages[1];
        assert_eq!(cfg.title, "Install");
        assert_eq!(cfg.section, "Configure");
        assert_eq!(cfg.url, "https://docs.example.test/mke4/install/#config");
        assert!(cfg.text.contains("`replicas`"));
        assert!(
            cfg.text.contains("```\nspec:\n  replicas: 3"),
            "{}",
            cfg.text
        );
        assert!(cfg.text.contains("- one\n- two"));
        assert!(b.passages[0].text.contains("installer & wait"));
    }

    #[test]
    fn an_index_that_changed_is_refused() {
        let s = Source {
            product: "mke".into(),
            version: "4.2.2".into(),
            repository: String::new(),
            commit: String::new(),
            index: "https://docs.example.test/search_index.json".into(),
            sha256: "0".repeat(64),
            dir: String::new(),
            mkdocs: String::new(),
            style: String::new(),
            url: "https://docs.example.test/".into(),
            license: "CC-BY-4.0".into(),
            vars: HashMap::new(),
            exclude: vec![],
        };
        let err = s.build_index(b"{\"docs\":[]}").unwrap_err().to_string();
        assert!(err.contains("has changed"), "{err}");
    }

    #[test]
    fn the_shipped_manifest_is_one_bundles_can_be_made_from() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs-sources.yaml");
        let m = read_manifest(&path).unwrap();
        assert!(m.sources.iter().any(|s| s.product == "k0rdent"));
    }

    #[test]
    fn the_manifest_refuses_a_branch() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "m.yaml",
            "sources:\n  - product: kui\n    version: 1.0.0\n    repository: https://example.test/kui.git\n    commit: main\n    url: https://docs.example.test/\n    license: MIT\n",
        );
        let err = read_manifest(&dir.path().join("m.yaml"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("full commit id"), "{err}");
    }
}
