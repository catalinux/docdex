//! Repository-owned relationships between searchable sources and their assets.
use super::{file_location_exclusion, table, Hit, Indexer};
use crate::path_utils::normalize_repo_relative_string;
use anyhow::{anyhow, ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MANIFEST_PATH: &str = ".docdex/documents.toml";
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
const MAX_POINTER_BYTES: u64 = 1024;
const POINTER_VERSION: &str = "https://git-lfs.github.com/spec/v1";
const POINTER_VERSIONS: &[&str] = &[
    POINTER_VERSION,
    "https://hawser.github.com/spec/v1",
    "http://git-media.io/v/2",
];
const MAX_LINKS: usize = 8;
const MAX_ASSETS: usize = 64;
const MAX_PAGES: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    #[serde(default)]
    documents: Vec<Document>,
    #[serde(default)]
    tables: Vec<Table>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    reference: String,
    year: u16,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    path: String,
    role: String,
    stage: Option<EvidenceStage>,
    #[serde(default)]
    pages: Vec<Page>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum EvidenceStage {
    RawIndex,
    ExtractedText,
    EvaluatedEvidence,
    AcceptedFact,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Page {
    path: String,
    number: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    path: String,
    reference_column: String,
    year_column: String,
    role: String,
    stage: Option<EvidenceStage>,
    page: Option<TablePage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TablePage {
    column: String,
    target_role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct LfsPointer {
    oid: String,
    size_bytes: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Availability {
    Available,
    Missing,
    Unavailable,
    InvalidLfsPointer,
    LfsPointer(LfsPointer),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct RelatedAsset {
    path: String,
    role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stage: Option<EvidenceStage>,
    availability: Availability,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "crate::index::documents::is_false")]
    pages_truncated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct DocumentMatch {
    reference: String,
    year: u16,
    source_role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_stage: Option<EvidenceStage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    source_pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "crate::index::documents::is_false")]
    source_pages_truncated: bool,
    assets: Vec<RelatedAsset>,
    #[serde(default, skip_serializing_if = "crate::index::documents::is_false")]
    assets_truncated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DocumentLinks {
    matches: Vec<DocumentMatch>,
    #[serde(default, skip_serializing_if = "crate::index::documents::is_false")]
    matches_truncated: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

struct Catalog {
    documents: Vec<Document>,
    by_reference: BTreeMap<String, BTreeMap<u16, usize>>,
    by_path: HashMap<String, Vec<(usize, usize)>>,
    tables: HashMap<String, Table>,
}

pub(super) fn normalized_path(raw: &str) -> Result<String> {
    // Treat both separator spellings consistently on all hosts. A colon also
    // excludes Windows drive-relative paths and alternate data streams.
    ensure!(
        raw.len() <= 512 && !raw.contains(':') && !raw.chars().any(char::is_control),
        "invalid asset path"
    );
    normalize_repo_relative_string(&raw.replace('\\', "/"))
        .ok_or_else(|| anyhow!("expected a repository-relative asset path"))
}

fn validate_label(s: &str, max_bytes: usize) -> Result<()> {
    ensure!(
        !s.is_empty() && s.len() <= max_bytes && s.trim() == s && !s.chars().any(char::is_control),
        "invalid document metadata label"
    );
    Ok(())
}

impl Catalog {
    fn parse(text: &str) -> Result<Self> {
        let Manifest {
            version,
            mut documents,
            tables,
        } = toml::from_str(text).map_err(|error| {
            // TOML diagnostics can quote the source. Keep catalog values out of logs.
            anyhow!(
                "invalid documents TOML near byte {}",
                error.span().map_or(0, |span| span.start)
            )
        })?;
        ensure!(version == 1, "unsupported documents manifest version");
        let mut by_reference: BTreeMap<String, BTreeMap<u16, usize>> = BTreeMap::new();
        let mut by_path: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        documents.sort_by(|a, b| (&a.reference, a.year).cmp(&(&b.reference, b.year)));
        for (index, document) in documents.iter_mut().enumerate() {
            validate_label(&document.reference, 128)?;
            ensure!((1..=9999).contains(&document.year), "invalid document year");
            ensure!(
                !document.assets.is_empty(),
                "a document must declare at least one asset"
            );
            ensure!(
                by_reference
                    .entry(document.reference.clone())
                    .or_default()
                    .insert(document.year, index)
                    .is_none(),
                "duplicate document reference and year"
            );
            let mut paths = HashSet::new();
            for (asset_index, asset) in document.assets.iter_mut().enumerate() {
                asset.path = normalized_path(&asset.path)?;
                validate_label(&asset.role, 64)?;
                ensure!(
                    paths.insert(asset.path.clone()),
                    "duplicate asset path within a document"
                );
                by_path
                    .entry(asset.path.clone())
                    .or_default()
                    .push((index, asset_index));
            }
            for asset in &mut document.assets {
                for page in &mut asset.pages {
                    page.path = normalized_path(&page.path)?;
                    ensure!(
                        paths.contains(&page.path),
                        "page target must be an asset of the same document"
                    );
                    ensure!(page.number > 0, "page numbers are one-based");
                    if let Some(label) = &page.label {
                        validate_label(label, 64)?;
                    }
                }
            }
        }
        let mut by_table = HashMap::new();
        for mut binding in tables {
            binding.path = normalized_path(&binding.path)?;
            ensure!(
                table::delimiter(&binding.path).is_some(),
                "a table binding must name a CSV or TSV file"
            );
            validate_label(&binding.reference_column, 128)?;
            validate_label(&binding.year_column, 128)?;
            validate_label(&binding.role, 64)?;
            ensure!(
                binding.reference_column != binding.year_column,
                "reference and year columns must differ"
            );
            if let Some(page) = &binding.page {
                validate_label(&page.column, 128)?;
                validate_label(&page.target_role, 64)?;
            }
            ensure!(
                !by_path.contains_key(&binding.path),
                "a table binding and an asset cannot share a source path"
            );
            ensure!(
                by_table.insert(binding.path.clone(), binding).is_none(),
                "duplicate table binding"
            );
        }
        Ok(Self {
            documents,
            by_reference,
            by_path,
            tables: by_table,
        })
    }
}

fn table_value<'a>(headers: &[String], values: &'a [String], name: &str) -> Option<&'a str> {
    let mut positions = headers
        .iter()
        .enumerate()
        .filter(|(_, header)| header.as_str() == name);
    let (position, _) = positions.next()?;
    if positions.next().is_some() {
        return None;
    }
    values.get(position).map(|value| value.trim())
}

fn has_pointer_marker(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let header = bytes
        .split(|byte| *byte == b'\n')
        .next()
        .unwrap_or_default();
    let mut fields = header
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty());
    // Keep recognizable placeholders in the invalid-pointer path even when
    // their version line fails the strict parser.
    fields.next() == Some(b"version")
        && fields.next().is_some_and(|url| {
            POINTER_VERSIONS
                .iter()
                .any(|version| url.starts_with(version.as_bytes()))
        })
}

fn pointer_oid(value: &str) -> Option<&str> {
    let digest = value.strip_prefix("sha256:")?;
    (digest.len() == 64
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then_some(value)
}

fn parse_pointer(body: &str) -> Option<LfsPointer> {
    if body.len() as u64 >= MAX_POINTER_BYTES {
        return None;
    }
    let mut lines = body.lines();
    let version = lines.next()?.strip_prefix("version ")?;
    if !POINTER_VERSIONS.contains(&version) {
        return None;
    }
    let mut extension_priorities = HashSet::new();
    let oid_line = loop {
        let line = lines.next()?;
        if let Some(extension) = line.strip_prefix("ext-") {
            let (key, value) = extension.split_once(' ')?;
            let (priority, name) = key.split_once('-')?;
            let [priority] = priority.as_bytes() else {
                return None;
            };
            if !priority.is_ascii_digit()
                || !name.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_')
                || !extension_priorities.insert(*priority)
            {
                return None;
            }
            pointer_oid(value)?;
        } else {
            break line;
        }
    };
    let oid = pointer_oid(oid_line.strip_prefix("oid ")?)?;
    let size = lines.next()?.strip_prefix("size ")?;
    if size.is_empty() || !size.bytes().all(|byte| byte.is_ascii_digit()) || lines.next().is_some()
    {
        return None;
    }
    Some(LfsPointer {
        oid: oid.to_owned(),
        size_bytes: size.parse::<i64>().ok()?.try_into().ok()?,
    })
}

pub(super) fn is_lfs_pointer(body: &str) -> bool {
    parse_pointer(body).is_some()
}

pub(super) struct Lookup<'a> {
    indexer: &'a Indexer,
    catalog: Catalog,
    availability: HashMap<String, Option<Availability>>,
}

impl<'a> Lookup<'a> {
    pub(super) fn load(indexer: &'a Indexer) -> Result<Option<Self>> {
        // Encrypted search uses only its published snapshot. Its live checkout
        // is neither a source of index evidence nor necessarily available.
        if indexer.config().repo_encryption().is_enabled() {
            return Ok(None);
        }
        let root = indexer.repo_root();
        let file = match root.join(MANIFEST_PATH).canonicalize() {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            file.starts_with(root)
                && !file.starts_with(&indexer.canonical_state_dir)
                && file.is_file(),
            "document manifest must be a regular file inside the repository"
        );
        let mut content = String::new();
        File::open(file)?
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_string(&mut content)?;
        ensure!(
            content.len() as u64 <= MAX_MANIFEST_BYTES,
            "document manifest exceeds size limit"
        );
        Ok(Some(Self {
            indexer,
            catalog: Catalog::parse(&content)?,
            availability: HashMap::new(),
        }))
    }

    pub(super) fn attach(&mut self, hit: &mut Hit, row: Option<(&[String], &str)>) {
        let mut matches = Vec::new();
        let mut matches_truncated = false;
        if let Some(binding) = self.catalog.tables.get(&hit.rel_path) {
            if let Some((document, page)) = Self::match_table(&self.catalog, binding, row) {
                let mut assets = AssetLookup {
                    indexer: self.indexer,
                    cache: &mut self.availability,
                };
                let found = assets.make_match(
                    document,
                    &binding.role,
                    binding.stage,
                    page.as_slice(),
                    None,
                );
                if !found.assets.is_empty() {
                    matches.push(found);
                }
            }
        } else if let Some(entries) = self.catalog.by_path.get(&hit.rel_path) {
            for &(index, asset_index) in entries {
                let doc = &self.catalog.documents[index];
                let asset = &doc.assets[asset_index];
                if matches.len() == MAX_LINKS {
                    matches_truncated = true;
                    break;
                }
                let mut assets = AssetLookup {
                    indexer: self.indexer,
                    cache: &mut self.availability,
                };
                matches.push(assets.make_match(
                    doc,
                    &asset.role,
                    asset.stage,
                    &asset.pages,
                    Some(asset_index),
                ));
            }
        }
        if !matches.is_empty() {
            if let Some(provenance) = &mut hit.provenance {
                provenance.document_links = Some(DocumentLinks {
                    matches,
                    matches_truncated,
                });
            }
        }
    }

    fn match_table<'cat>(
        catalog: &'cat Catalog,
        binding: &Table,
        row: Option<(&[String], &str)>,
    ) -> Option<(&'cat Document, Option<Page>)> {
        let (headers, body) = row?;
        let values = table::cells(&binding.path, body).ok()?;
        let reference = table_value(headers, &values, &binding.reference_column)?;
        let year = table_value(headers, &values, &binding.year_column)?
            .parse::<u16>()
            .ok()?;
        let index = *catalog.by_reference.get(reference)?.get(&year)?;
        let document = &catalog.documents[index];
        let page = binding.page.as_ref().and_then(|binding| {
            let number = table_value(headers, &values, &binding.column)?
                .parse::<u32>()
                .ok()?;
            let mut targets = document
                .assets
                .iter()
                .filter(|asset| asset.role == binding.target_role);
            let target = targets.next()?;
            (number > 0 && targets.next().is_none()).then(|| Page {
                path: target.path.clone(),
                number,
                label: None,
            })
        });
        Some((document, page))
    }
}

struct AssetLookup<'a> {
    indexer: &'a Indexer,
    cache: &'a mut HashMap<String, Option<Availability>>,
}

impl AssetLookup<'_> {
    fn availability(&mut self, path: &str) -> Option<Availability> {
        self.cache
            .entry(path.to_owned())
            .or_insert_with(|| asset_availability(self.indexer, path))
            .clone()
    }

    fn pages(&mut self, source_pages: &[Page]) -> (Vec<Page>, bool) {
        let mut pages: Vec<_> = source_pages
            .iter()
            .filter(|page| self.availability(&page.path).is_some())
            .take(MAX_PAGES + 1)
            .cloned()
            .collect();
        let truncated = pages.len() > MAX_PAGES;
        pages.truncate(MAX_PAGES);
        (pages, truncated)
    }

    fn make_match(
        &mut self,
        doc: &Document,
        source_role: &str,
        source_stage: Option<EvidenceStage>,
        source_pages: &[Page],
        matched_asset: Option<usize>,
    ) -> DocumentMatch {
        let (source_pages, source_pages_truncated) = self.pages(source_pages);
        let mut assets = Vec::new();
        let mut assets_truncated = false;
        let asset_indices = matched_asset
            .into_iter()
            .chain((0..doc.assets.len()).filter(|index| Some(*index) != matched_asset));
        for index in asset_indices {
            let asset = &doc.assets[index];
            let Some(availability) = self.availability(&asset.path) else {
                continue;
            };
            if assets.len() == MAX_ASSETS {
                assets_truncated = true;
                break;
            }
            let (pages, pages_truncated) = self.pages(&asset.pages);
            assets.push(RelatedAsset {
                path: asset.path.clone(),
                role: asset.role.clone(),
                stage: asset.stage,
                availability,
                pages,
                pages_truncated,
            });
        }
        DocumentMatch {
            reference: doc.reference.clone(),
            year: doc.year,
            source_role: source_role.into(),
            source_stage,
            source_pages,
            source_pages_truncated,
            assets,
            assets_truncated,
        }
    }
}

pub(super) fn location_allowed(indexer: &Indexer, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(indexer.repo_root()) else {
        return false;
    };
    !path.starts_with(&indexer.canonical_state_dir)
        && file_location_exclusion(path, relative, indexer.config()).is_none()
}

fn asset_availability(indexer: &Indexer, path: &str) -> Option<Availability> {
    let path: PathBuf = indexer.repo_root().join(path);
    if !location_allowed(indexer, &path) {
        return None;
    }
    let resolved = match path.canonicalize() {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // Validate the existing prefix too, including a symlinked parent.
            let parent = path
                .ancestors()
                .skip(1)
                .find_map(|ancestor| ancestor.canonicalize().ok())?;
            return location_allowed(indexer, &parent).then_some(Availability::Missing);
        }
        Err(_) => return None,
    };
    if !location_allowed(indexer, &resolved) {
        return None;
    }
    let metadata = resolved.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    if metadata.len() >= MAX_POINTER_BYTES {
        return Some(Availability::Available);
    }
    let mut bytes = Vec::new();
    if File::open(resolved)
        .and_then(|file| file.take(MAX_POINTER_BYTES).read_to_end(&mut bytes))
        .is_err()
    {
        return Some(Availability::Unavailable);
    }
    if bytes.len() as u64 >= MAX_POINTER_BYTES || !has_pointer_marker(&bytes) {
        return Some(Availability::Available);
    }
    Some(
        std::str::from_utf8(&bytes)
            .ok()
            .and_then(parse_pointer)
            .map_or(Availability::InvalidLfsPointer, Availability::LfsPointer),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_document_keys_and_page_targets() {
        let valid = r#"
version = 1
[[documents]]
reference = "reference"
year = 1895
assets = [
    { path = "archive/index.txt", role = "index", pages = [{ path = "archive/scan.pdf", number = 1 }] },
    { path = "archive/scan.pdf", role = "scan" },
]
"#;
        assert!(Catalog::parse(valid).is_ok());
        assert!(Catalog::parse(&valid.replace("number = 1", "number = 0")).is_err());
        assert!(Catalog::parse(
            &valid.replace("archive/scan.pdf\", number", "other/scan.pdf\", number")
        )
        .is_err());
        for unsafe_path in [
            "../outside.pdf",
            "C:/outside.pdf",
            "/absolute/scan.pdf",
            "C:outside.pdf",
        ] {
            assert!(Catalog::parse(&valid.replace("archive/scan.pdf", unsafe_path)).is_err());
        }
        // A second document with the same composite key is ambiguous.
        let (_, document) = valid.split_once("[[documents]]").unwrap();
        let duplicate = format!("{valid}\n[[documents]]{document}");
        assert!(Catalog::parse(&duplicate).is_err());
    }

    #[test]
    fn ambiguous_and_missing_table_columns_do_not_resolve() {
        let headers = ["cota".into(), "an".into(), "an".into()];
        let values = [" archival ref ".into(), "1895".into()];
        assert_eq!(table_value(&headers, &values, "cota"), Some("archival ref"));
        assert_eq!(table_value(&headers, &values, "an"), None);
        assert_eq!(table_value(&headers, &values[..0], "cota"), None);
        assert_eq!(table_value(&headers, &values, "pagina"), None);
    }

    #[test]
    fn detects_standard_lfs_pointers_without_reading_large_blobs() {
        let oid = "ab".repeat(32);
        let pointer = format!("version {POINTER_VERSION}\noid sha256:{oid}\nsize 1250\n");
        let expected = LfsPointer {
            oid: format!("sha256:{oid}"),
            size_bytes: 1250,
        };
        assert_eq!(parse_pointer(&pointer), Some(expected.clone()));
        assert_eq!(
            parse_pointer(&pointer.replace('\n', "\r\n")),
            Some(expected)
        );
        assert!(!is_lfs_pointer(&pointer.replace(&oid, "1234")));
        assert!(!is_lfs_pointer(&pointer.replace("1250", "-1")));
        assert!(!is_lfs_pointer(
            &(pointer + &"x".repeat(MAX_POINTER_BYTES as usize))
        ));
    }

    #[test]
    fn recognizes_legacy_headers_and_validates_pointer_extensions() {
        let oid = "ab".repeat(32);
        let expected = LfsPointer {
            oid: format!("sha256:{oid}"),
            size_bytes: 1250,
        };
        for version in POINTER_VERSIONS {
            let pointer = format!(
                "version {version}\next-0-example sha256:{oid}\noid sha256:{oid}\nsize 1250\n"
            );
            assert_eq!(parse_pointer(&pointer), Some(expected.clone()));
            assert!(!is_lfs_pointer(&pointer.replace(
                &format!("ext-0-example sha256:{oid}"),
                "ext-0-example invalid"
            )));
            assert!(!is_lfs_pointer(&pointer.replace(
                "ext-0-example",
                &format!("ext-0-duplicate sha256:{oid}\next-0-example")
            )));
        }
    }

    #[test]
    fn recognizes_damaged_pointer_headers_for_availability_only() {
        let oid = "ab".repeat(32);
        for version in POINTER_VERSIONS {
            for header in [
                format!("version {version} "),
                format!(" version\t{version}"),
                format!("version {version}!"),
                format!("\u{feff}version {version}"),
            ] {
                let pointer = format!("{header}\noid sha256:{oid}\nsize 1250\n");
                assert!(has_pointer_marker(pointer.as_bytes()));
                assert!(!is_lfs_pointer(&pointer));
            }
        }
        assert!(!has_pointer_marker(b"%PDF-1.7\n"));
        assert!(!has_pointer_marker(b"version https://example.net/v1\n"));
    }

    #[test]
    fn document_relationships_are_repo_scoped() -> Result<()> {
        use crate::index::IndexConfig;
        use std::fs;

        let parent = tempfile::tempdir()?;
        let index = |year: u16| -> Result<Indexer> {
            let root = parent.path().join(year.to_string());
            fs::create_dir_all(root.join(".docdex"))?;
            fs::write(root.join("note.md"), "sharedmarker")?;
            fs::write(
                root.join(MANIFEST_PATH),
                format!(
                    "version = 1\n[[documents]]\nreference = \"shared\"\nyear = {year}\n\
                     assets = [{{ path = \"note.md\", role = \"note\" }}]"
                ),
            )?;
            let config = IndexConfig::with_overrides(
                &root,
                Some(parent.path().join("indexes")),
                vec![],
                vec![],
                true,
            )?;
            let index = Indexer::with_config(root, config)?;
            index.reindex_all_blocking()?;
            Ok(index)
        };
        let earlier = index(1895)?;
        let later = index(1912)?;
        for (index, expected) in [(earlier, 1895), (later, 1912)] {
            let hits = index.search("sharedmarker", 5)?;
            assert_eq!(hits.len(), 1);
            let links = hits[0]
                .provenance
                .as_ref()
                .unwrap()
                .document_links
                .as_ref()
                .unwrap();
            assert_eq!(links.matches.len(), 1);
            assert_eq!(links.matches[0].year, expected);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn asset_symlinks_are_scoped_to_the_repository() -> Result<()> {
        use crate::index::IndexConfig;
        use std::{fs, os::unix::fs::symlink};

        let root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let state = tempfile::tempdir()?;
        fs::write(outside.path().join("original.pdf"), "outside file")?;
        symlink(outside.path(), root.path().join("redirect"))?;
        let config = IndexConfig::with_overrides(
            root.path(),
            Some(state.path().to_path_buf()),
            vec![],
            vec![],
            true,
        )?;
        let index = Indexer::with_config(root.path().into(), config)?;
        assert!(asset_availability(&index, "redirect/original.pdf").is_none());
        assert!(asset_availability(&index, "redirect/missing.pdf").is_none());
        Ok(())
    }
}
