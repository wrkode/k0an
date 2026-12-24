//! The BM25 passage index, ported from the k0rdent console so the same question
//! finds the same passages in both.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use serde::Serialize;

use crate::{Bundle, Passage};

/// A passage found for a question, with what it is the documentation of.
#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub passage: Passage,
    pub product: String,
    pub version: String,
    #[serde(skip)]
    pub score: f64,
}

/// One bundle an index holds.
#[derive(Debug, Clone, Serialize)]
pub struct Product {
    pub name: String,
    pub version: String,
    pub license: String,
    pub source: String,
    pub passages: usize,
}

struct Indexed {
    hit: Hit,
    length: f64,
}

/// Finds passages by the words they share with a question (BM25): a word counts
/// for more the rarer it is across the docs, and a passage is not favoured for
/// being long.
#[derive(Default)]
pub struct Index {
    passages: Vec<Indexed>,
    /// For each word, the passages that hold it and how often.
    postings: HashMap<String, Vec<(usize, f64)>>,
    average: f64,
    products: Vec<Product>,
}

/// A word in a page's title or a section's heading says more about what a
/// passage is about than the same word in its body.
const HEADING_WEIGHT: f64 = 3.0;

static COMMON: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "a an and are as at be by for from has have how i in is it its of on or that the this to was what when where which with you your can do does not if then than so we"
        .split_whitespace()
        .collect()
});

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || c == '.'
}

/// The words text is searched by: lowercase, with the dots, dashes and
/// underscores that hold a name such as kube-apiserver together kept, and its
/// parts counted too.
pub(crate) fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = text.to_lowercase();
    for field in lower.split(|c: char| !is_word_char(c)) {
        let field = field.trim_matches(|c| c == '-' || c == '_' || c == '.');
        if field.len() < 2 || COMMON.contains(field) {
            continue;
        }
        out.push(field.to_string());
        let parts: Vec<&str> = field
            .split(['-', '_', '.'])
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() > 1 {
            for part in parts {
                if part.len() >= 2 && !COMMON.contains(part) {
                    out.push(part.to_string());
                }
            }
        }
    }
    out
}

/// A version such as v1.4.2 as its numbers; what is not a number counts as zero.
fn numbers(version: &str) -> [u64; 3] {
    let mut out = [0; 3];
    let v = version.trim().trim_start_matches('v');
    for (at, part) in v.splitn(4, '.').take(3).enumerate() {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        out[at] = digits.parse().unwrap_or(0);
    }
    out
}

fn newer(a: &str, b: &str) -> bool {
    let (l, r) = (numbers(a), numbers(b));
    if l != r {
        return l > r;
    }
    a > b
}

impl Index {
    /// Makes the bundles searchable together.
    pub fn new(bundles: Vec<Bundle>) -> Self {
        let mut index = Index::default();
        let mut total = 0.0;
        for bundle in bundles {
            index.products.push(Product {
                name: bundle.product.clone(),
                version: bundle.version.clone(),
                license: bundle.license.clone(),
                source: bundle.source.clone(),
                passages: bundle.passages.len(),
            });
            for passage in bundle.passages {
                let mut counts: BTreeMap<String, f64> = BTreeMap::new();
                for w in words(&passage.text) {
                    *counts.entry(w).or_default() += 1.0;
                }
                for w in words(&format!("{} {}", passage.title, passage.section)) {
                    *counts.entry(w).or_default() += HEADING_WEIGHT;
                }
                let at = index.passages.len();
                let mut length = 0.0;
                for (w, c) in counts {
                    index.postings.entry(w).or_default().push((at, c));
                    length += c;
                }
                total += length;
                index.passages.push(Indexed {
                    hit: Hit {
                        passage,
                        product: bundle.product.clone(),
                        version: bundle.version.clone(),
                        score: 0.0,
                    },
                    length,
                });
            }
        }
        if !index.passages.is_empty() {
            index.average = total / index.passages.len() as f64;
        }
        index
    }

    /// What the index holds.
    pub fn products(&self) -> &[Product] {
        &self.products
    }

    /// Whether some product's docs are installed in more than one version, which
    /// is when it matters what the installation runs.
    pub fn several(&self) -> bool {
        let mut seen = HashSet::new();
        self.products.iter().any(|p| !seen.insert(p.name.as_str()))
    }

    /// The version of each product a search reads. Where one version is
    /// installed it is that one. Where several are, the one closest to what is
    /// wanted: the same version, else the newest of the same minor release, else
    /// the newest at or below it, else the newest of all.
    pub fn chosen(&self, wanted: &HashMap<String, String>) -> HashMap<String, String> {
        let mut installed: HashMap<&str, Vec<&str>> = HashMap::new();
        for p in &self.products {
            installed.entry(&p.name).or_default().push(&p.version);
        }
        let mut chosen = HashMap::new();
        for (name, mut versions) in installed {
            versions.sort_by(|a, b| {
                if newer(a, b) {
                    std::cmp::Ordering::Less
                } else if newer(b, a) {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            });
            let mut pick = versions[0];
            let want = wanted
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            if !want.is_empty() {
                let target = numbers(want);
                let exact = versions.iter().position(|v| numbers(v) == target);
                let same_minor = versions.iter().position(|v| {
                    let h = numbers(v);
                    h[0] == target[0] && h[1] == target[1]
                });
                let below = versions.iter().position(|v| !newer(v, want));
                if let Some(at) = exact.or(same_minor).or(below) {
                    pick = versions[at];
                }
            }
            chosen.insert(name.to_string(), pick.to_string());
        }
        chosen
    }

    /// The passages that best match a question, best first. `product` narrows
    /// it to one product's docs; of a product installed in several versions it
    /// reads the one `chosen` gives for `wanted`.
    pub fn search(
        &self,
        question: &str,
        product: Option<&str>,
        wanted: &HashMap<String, String>,
        limit: usize,
    ) -> Vec<Hit> {
        if self.passages.is_empty() {
            return Vec::new();
        }
        let chosen = self.chosen(wanted);
        let allowed = |at: usize| {
            let h = &self.passages[at].hit;
            product.is_none_or(|p| h.product.eq_ignore_ascii_case(p))
                && chosen.get(&h.product) == Some(&h.version)
        };
        const K1: f64 = 1.2;
        const B: f64 = 0.75;
        let n = self.passages.len() as f64;
        let mut scores: HashMap<usize, f64> = HashMap::new();
        let mut seen = HashSet::new();
        for w in words(question) {
            if !seen.insert(w.clone()) {
                continue;
            }
            let Some(holders) = self.postings.get(&w) else {
                continue;
            };
            let df = holders.len() as f64;
            let rarity = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            for &(at, count) in holders {
                if !allowed(at) {
                    continue;
                }
                let len = self.passages[at].length;
                *scores.entry(at).or_default() +=
                    rarity * count * (K1 + 1.0) / (count + K1 * (1.0 - B + B * len / self.average));
            }
        }
        let mut ranked: Vec<(usize, f64)> = scores.into_iter().collect();
        // Ties go to the passage that comes first by address, so the same
        // question always gets the same answer.
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    self.passages[a.0]
                        .hit
                        .passage
                        .url
                        .cmp(&self.passages[b.0].hit.passage.url)
                })
        });
        ranked
            .into_iter()
            .take(limit)
            .map(|(at, score)| {
                let mut hit = self.passages[at].hit.clone();
                hit.score = score;
                hit
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(title: &str, section: &str, text: &str) -> Passage {
        Passage {
            title: title.into(),
            section: section.into(),
            url: format!("https://docs.example.test/{}/", title.to_lowercase()),
            text: text.into(),
        }
    }

    fn bundle(product: &str, version: &str, passages: Vec<Passage>) -> Bundle {
        Bundle {
            product: product.into(),
            version: version.into(),
            license: "CC-BY-4.0".into(),
            source: String::new(),
            passages,
        }
    }

    fn sample() -> Index {
        Index::new(vec![
            bundle(
                "k0rdent",
                "1.13.0",
                vec![
                    passage(
                        "ClusterDeployment",
                        "Upgrading",
                        "To upgrade a cluster set spec.template to one of status.availableUpgrades.",
                    ),
                    passage(
                        "Credentials",
                        "",
                        "A Credential names the identity a ClusterDeployment uses. Upgrade notes elsewhere.",
                    ),
                ],
            ),
            bundle(
                "k0s",
                "1.37.4",
                vec![passage(
                    "Autopilot",
                    "",
                    "Autopilot upgrades k0s controllers and workers with a Plan. kube-apiserver restarts.",
                )],
            ),
        ])
    }

    #[test]
    fn ranks_a_page_about_the_question_above_one_that_mentions_it() {
        let hits = sample().search(
            "upgrade clusterdeployment template",
            None,
            &HashMap::new(),
            5,
        );
        assert_eq!(hits[0].passage.title, "ClusterDeployment");
    }

    #[test]
    fn finds_a_name_by_its_parts_and_whole() {
        let idx = sample();
        for q in ["kube-apiserver", "apiserver"] {
            let hits = idx.search(q, None, &HashMap::new(), 5);
            assert_eq!(hits[0].passage.title, "Autopilot", "{q}");
        }
    }

    #[test]
    fn keeps_to_one_product_when_asked() {
        let hits = sample().search("autopilot controllers", Some("k0s"), &HashMap::new(), 5);
        assert!(hits.iter().all(|h| h.product == "k0s"));
        assert!(!hits.is_empty());
    }

    #[test]
    fn finds_nothing_for_words_the_docs_do_not_have() {
        assert!(
            sample()
                .search("zebra giraffe", None, &HashMap::new(), 5)
                .is_empty()
        );
    }

    #[test]
    fn reads_the_version_closest_to_what_is_installed() {
        let idx = Index::new(vec![
            bundle("k0rdent", "1.12.0", vec![passage("Old", "", "widget")]),
            bundle("k0rdent", "1.13.0", vec![passage("New", "", "widget")]),
            bundle("k0rdent", "1.13.2", vec![passage("Newer", "", "widget")]),
        ]);
        assert!(idx.several());
        let want = |v: &str| HashMap::from([("k0rdent".to_string(), v.to_string())]);
        assert_eq!(idx.chosen(&HashMap::new())["k0rdent"], "1.13.2");
        assert_eq!(idx.chosen(&want("1.13.0"))["k0rdent"], "1.13.0");
        assert_eq!(idx.chosen(&want("v1.13.1"))["k0rdent"], "1.13.2");
        assert_eq!(idx.chosen(&want("1.12.7"))["k0rdent"], "1.12.0");
        assert_eq!(idx.chosen(&want("1.11.0"))["k0rdent"], "1.13.2");
        let hits = idx.search("widget", None, &want("1.12.0"), 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].passage.title, "Old");
    }

    #[test]
    fn words_keep_names_and_drop_common_words() {
        assert_eq!(
            words("How is the cert_manager ready?"),
            vec!["cert_manager", "cert", "manager", "ready"]
        );
    }
}
