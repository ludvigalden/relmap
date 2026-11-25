//! The rkyv lock archive of one changelog period. A lock has no
//! schema number and no migration: whatever cannot be used is
//! re-created from its sources.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use blake3::Hasher;
use rkyv::{Archive, Deserialize, Serialize};

/// The bytes every lock begins with, so a stray file is never taken
/// for one.
const MAGIC: [u8; 8] = *b"relmaplk";

/// The header's size: the magic, the compatibility identity, the source
/// fingerprint, the body digest, and the body length.
const HEADER: usize = 112;

/// The width of every hash the header stores.
const HASH: usize = 32;

/// What the compatibility identity covers: the archive format's
/// controls and the archive types. Hand-written, and moved whenever
/// either changes; it is a content claim, not a schema number.
const LAYOUT: &str = "rkyv 0.8, little-endian, aligned, pointer width 32; \
Body { family: String, period: String, documents: Vec<Document> }, \
Document { path: String, bytes: Vec<u8> }, documents sorted by path";

/// The families a period lock covers: every dated family but the
/// configuration, which no period holds.
const FAMILIES: [&str; 3] = ["changes", "releases", "rewrites"];

/// One locked document: its path relative to its family directory, and
/// its bytes verbatim.
#[derive(Archive, Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Document {
    /// The document's path, as `2026/09/30/<slug>.kdl` spells it.
    pub path: String,
    /// The document's bytes, exactly as they sit in its file.
    pub bytes: Vec<u8>,
}

/// A month or a year of one family, the unit a lock covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Period {
    family: &'static str,
    year: String,
    month: Option<String>,
}

impl Period {
    /// Parse the target a command names: `<family>/<YYYY>` for a year,
    /// `<family>/<YYYY>/<MM>` for a month. Only the three dated
    /// families lock.
    pub fn parse(target: &str) -> Result<Period, String> {
        let shape = "a lock target is <family>/<YYYY> or <family>/<YYYY>/<MM> \
with family changes, releases or rewrites";
        let mut parts = target.split('/');
        let family = parts.next().unwrap_or_default();
        let years = parts.next().unwrap_or_default();
        let month = parts.next();
        if parts.next().is_some() || !FAMILIES.contains(&family) {
            return Err(format!("{target} names no lock: {shape}"));
        }
        if years.len() != 4 || !years.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("{target} names no lock: {shape}"));
        }
        let month = match month {
            None => None,
            Some(month) => {
                let number = if month.len() == 2 && month.bytes().all(|b| b.is_ascii_digit()) {
                    month.parse::<u8>().ok()
                } else {
                    None
                };
                match number {
                    Some(n) if (1..=12).contains(&n) => Some(month.to_owned()),
                    _ => return Err(format!("{target} names no lock: {shape}")),
                }
            }
        };
        Ok(Period {
            family: FAMILIES[FAMILIES
                .iter()
                .position(|f| *f == family)
                .expect("checked above")],
            year: years.to_owned(),
            month,
        })
    }

    /// The family the period belongs to.
    pub fn family(&self) -> &str {
        self.family
    }

    /// The period's own name, as `2026-09` or `2026` spells it.
    pub fn period(&self) -> String {
        match &self.month {
            Some(month) => format!("{}-{month}", self.year),
            None => self.year.clone(),
        }
    }

    /// The target as a command names it: `<family>/<YYYY>[/<MM>]`.
    pub fn spelled(&self) -> String {
        match &self.month {
            Some(month) => format!("{}/{}/{}", self.family, self.year, month),
            None => format!("{}/{}", self.family, self.year),
        }
    }

    /// The period's directory under a changelog root.
    pub fn dir(&self, changelog: &Path) -> PathBuf {
        let dir = changelog.join(self.family).join(&self.year);
        match &self.month {
            Some(month) => dir.join(month),
            None => dir,
        }
    }

    /// The lock's path under a changelog root, beside the period
    /// directory it locks: `<family>/<YYYY>/<MM>.lock.rkyv` for a
    /// month, `<family>/<YYYY>.lock.rkyv` for a year.
    pub fn lock(&self, changelog: &Path) -> PathBuf {
        let family = changelog.join(self.family);
        match &self.month {
            Some(month) => family.join(&self.year).join(format!("{month}.lock.rkyv")),
            None => family.join(format!("{}.lock.rkyv", self.year)),
        }
    }

    /// The period's year, as `2026`.
    pub fn year_name(&self) -> &str {
        &self.year
    }

    /// The period's month, as `09`; `None` for a year.
    pub fn month_name(&self) -> Option<&str> {
        self.month.as_deref()
    }

    /// The year period holding this period: itself for a year.
    pub fn of_year(&self) -> Period {
        Period {
            family: self.family,
            year: self.year.clone(),
            month: None,
        }
    }

    /// The year period `<family>/<year>`, or `None` when either does
    /// not spell one.
    pub fn year(family: &str, year: &str) -> Option<Period> {
        Period::parse(&format!("{family}/{year}")).ok()
    }

    /// The month period `<family>/<year>/<month>`, or `None` when any
    /// part does not spell one.
    pub fn month(family: &str, year: &str, month: &str) -> Option<Period> {
        Period::parse(&format!("{family}/{year}/{month}")).ok()
    }
}

impl fmt::Display for Period {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.spelled())
    }
}

/// A BLAKE3 digest as the identity spellings write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint([u8; HASH]);

impl Fingerprint {
    /// `blake3:` followed by the digest's hex, the identity spelling.
    pub fn spelled(self) -> String {
        format!("blake3:{}", blake3::Hash::from(self.0).to_hex())
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.spelled())
    }
}

/// The fingerprint of a period's sources: BLAKE3 over the sorted
/// `(relative path, BLAKE3 of the bytes)` pairs of its documents. It
/// moves when any document's bytes change and when the path set
/// changes, and holds still otherwise.
pub fn fingerprint(documents: &[Document]) -> Fingerprint {
    let mut sorted: Vec<&Document> = documents.iter().collect();
    sorted.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let mut hasher = Hasher::new();
    hasher.update(b"relmap lock fingerprint");
    hasher.update(&[0]);
    for document in sorted {
        hasher.update(document.path.as_bytes());
        hasher.update(&[0]);
        hasher.update(blake3::hash(&document.bytes).as_bytes());
    }
    Fingerprint(*hasher.finalize().as_bytes())
}

/// The compatibility identity of a tool build: a BLAKE3 hash over the
/// build's own version and the archive layout. It is a content claim
/// that moves whenever the archive's meaning moves; a lock whose header
/// carries another value is re-created, never migrated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compat([u8; HASH]);

/// The compatibility identity of the tool build `tool_version`.
pub fn compat(tool_version: &str) -> Compat {
    let mut hasher = Hasher::new();
    hasher.update(b"relmap lock compatibility");
    hasher.update(&[0]);
    hasher.update(tool_version.as_bytes());
    hasher.update(&[0]);
    hasher.update(LAYOUT.as_bytes());
    Compat(*hasher.finalize().as_bytes())
}

/// The archived body of a lock.
#[derive(Archive, Debug, Deserialize, Serialize)]
struct Body {
    family: String,
    period: String,
    documents: Vec<Document>,
}

/// One period's lock: what it covers, its source fingerprint, and each
/// locked document verbatim.
#[derive(Clone, Debug)]
pub struct Lock {
    period: Period,
    fingerprint: Fingerprint,
    documents: Vec<Document>,
}

impl Lock {
    /// The lock of `period` over `documents`, which are sorted by their
    /// paths; the fingerprint of the same documents.
    pub fn new(period: Period, mut documents: Vec<Document>) -> Lock {
        documents.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
        let fingerprint = fingerprint(&documents);
        Lock {
            period,
            fingerprint,
            documents,
        }
    }

    /// The period the lock covers.
    pub fn period(&self) -> &Period {
        &self.period
    }

    /// The fingerprint of the sources the lock was written from.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// The locked documents, sorted by their paths.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// Whether the period's current sources still produce the lock's
    /// fingerprint; a caller that can see the sources re-hashes them
    /// and compares, so a stale lock never changes a result.
    pub fn matches(&self, documents: &[Document]) -> bool {
        self.fingerprint == fingerprint(documents)
    }

    /// The lock's bytes: the header, then the rkyv archive of its
    /// body. Byte-deterministic — documents sorted, no clock, fixed
    /// serialisation order — so two writings of the same sources give
    /// identical bytes.
    pub fn encode(&self, identity: Compat) -> Vec<u8> {
        let body = Body {
            family: self.period.family.to_owned(),
            period: self.period.period(),
            documents: self.documents.clone(),
        };
        let archived = rkyv::to_bytes::<rkyv::rancor::Error>(&body)
            .expect("plain strings and byte vectors always serialise");
        let mut bytes = Vec::with_capacity(HEADER + archived.len());
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&identity.0);
        bytes.extend_from_slice(&self.fingerprint.0);
        bytes.extend_from_slice(blake3::hash(&archived).as_bytes());
        bytes.extend_from_slice(&(archived.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&archived);
        bytes
    }
}

/// Why a lock cannot be used. Every reason ends the same way —
/// re-creation from the sources — and none is a migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Reason {
    /// The file holds fewer bytes than its own header names.
    Truncated,
    /// The bytes are not the archive they claim to be.
    Corrupt,
    /// Another build or archive layout wrote the lock.
    Compat,
    /// The sources' fingerprint differs from the one the lock stores.
    Fingerprint,
}

impl Reason {
    /// The reason as a report spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Truncated => "truncated",
            Reason::Corrupt => "corrupt",
            Reason::Compat => "compat",
            Reason::Fingerprint => "fingerprint",
        }
    }
}

/// A lock that cannot be used, naming why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invalid {
    reason: Reason,
    detail: String,
}

impl Invalid {
    /// Why the lock cannot be used.
    pub fn reason(&self) -> Reason {
        self.reason
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the lock is {} ({}); it is re-created from its sources",
            self.reason.as_str(),
            self.detail
        )
    }
}

fn truncated(detail: String) -> Invalid {
    Invalid {
        reason: Reason::Truncated,
        detail,
    }
}

fn corrupt(detail: String) -> Invalid {
    Invalid {
        reason: Reason::Corrupt,
        detail,
    }
}

/// Decode and validate a lock's bytes: the header first, so a mismatch
/// is named without reading the body, then the body's digest and rkyv
/// validation. `period` is the period the file is expected to cover.
pub fn decode(bytes: &[u8], period: &Period, identity: Compat) -> Result<Lock, Invalid> {
    if bytes.len() < HEADER {
        return Err(truncated(format!(
            "the file holds {} of the header's {HEADER} bytes",
            bytes.len()
        )));
    }
    let (magic, rest) = bytes.split_at(MAGIC.len());
    if magic != MAGIC {
        return Err(corrupt("the magic differs".to_owned()));
    }
    let (stored_compat, rest) = rest.split_at(HASH);
    if stored_compat != identity.0 {
        return Err(Invalid {
            reason: Reason::Compat,
            detail: "another build or archive layout wrote this lock".to_owned(),
        });
    }
    let (stored_fingerprint, rest) = rest.split_at(HASH);
    let (digest, rest) = rest.split_at(HASH);
    let (length, body) = rest.split_at(8);
    let length = u64::from_le_bytes(length.try_into().expect("eight bytes are a u64"));
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    if body.len() < length {
        return Err(truncated(format!(
            "the body holds {} of the {} bytes its header names",
            body.len(),
            length
        )));
    }
    if body.len() > length {
        return Err(corrupt(format!(
            "the body holds {} bytes where its header names {length}",
            body.len()
        )));
    }
    if blake3::hash(body).as_bytes() != digest {
        return Err(corrupt(
            "the body differs from the digest its header stores".to_owned(),
        ));
    }
    // The archive is validated where its types are aligned; the bytes
    // of a file read whole carry no such promise at the body's offset.
    let mut aligned = rkyv::util::AlignedVec::<16>::with_capacity(body.len());
    aligned.extend_from_slice(body);
    let body = rkyv::from_bytes::<Body, rkyv::rancor::Error>(&aligned)
        .map_err(|error| corrupt(format!("the archived body does not validate: {error}")))?;
    if body.family != period.family() || body.period != period.period() {
        return Err(corrupt(format!(
            "its body names {}/{}, not {}",
            body.family,
            body.period,
            period.spelled()
        )));
    }
    let documents = body.documents;
    let stored = Fingerprint(
        stored_fingerprint
            .try_into()
            .expect("thirty-two bytes are a hash"),
    );
    let from_documents = fingerprint(&documents);
    if stored != from_documents {
        return Err(corrupt(
            "its documents do not hash to the fingerprint its header stores".to_owned(),
        ));
    }
    Ok(Lock {
        period: period.clone(),
        fingerprint: stored,
        documents,
    })
}

/// Read and validate the lock at `path`: a file that cannot be read is
/// an `io::Error`; a file that can be read but not used is the
/// `Invalid` it carries. `period` is the period the file is expected
/// to cover.
pub fn load(path: &Path, period: &Period, identity: Compat) -> io::Result<Result<Lock, Invalid>> {
    let bytes = std::fs::read(path)?;
    Ok(decode(&bytes, period, identity))
}

/// Every lock that stands under a changelog root, year locks before
/// the month locks of their year, in family order then by period. Only
/// files whose names spell a period count: a stray file is no lock.
pub fn existing(changelog: &Path) -> io::Result<Vec<Period>> {
    let mut found = Vec::new();
    for family in FAMILIES {
        let dir = changelog.join(family);
        let mut years: Vec<String> = Vec::new();
        for (name, is_dir) in entries(&dir)? {
            let year = if is_dir {
                name.clone()
            } else {
                match name.strip_suffix(".lock.rkyv") {
                    Some(year) => year.to_owned(),
                    None => continue,
                }
            };
            if Period::year(family, &year).is_some() && !years.contains(&year) {
                years.push(year);
            }
        }
        years.sort();
        for year in years {
            let period = Period::year(family, &year).expect("checked above");
            if period.lock(changelog).is_file() {
                found.push(period);
            }
            for (name, is_dir) in entries(&dir.join(&year))? {
                let Some(month) = name.strip_suffix(".lock.rkyv") else {
                    continue;
                };
                if is_dir {
                    continue;
                }
                if let Some(period) = Period::month(family, &year, month) {
                    found.push(period);
                }
            }
        }
    }
    Ok(found)
}

/// Every month period of every dated family under a changelog root
/// whose directory holds a `.kdl` document, in family order then by
/// period.
pub fn months(changelog: &Path) -> io::Result<Vec<Period>> {
    let mut found = Vec::new();
    for family in FAMILIES {
        let dir = changelog.join(family);
        for (year, is_dir) in entries(&dir)? {
            if !is_dir || Period::year(family, &year).is_none() {
                continue;
            }
            for (month, is_dir) in entries(&dir.join(&year))? {
                let Some(period) = Period::month(family, &year, &month) else {
                    continue;
                };
                if is_dir && holds_documents(&period.dir(changelog))? {
                    found.push(period);
                }
            }
        }
    }
    Ok(found)
}

/// Whether `dir` holds a `.kdl` file at any depth.
fn holds_documents(dir: &Path) -> io::Result<bool> {
    for (name, is_dir) in entries(dir)? {
        let path = dir.join(&name);
        if is_dir {
            if holds_documents(&path)? {
                return Ok(true);
            }
        } else if path.extension().is_some_and(|ext| ext == "kdl") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Each entry of `dir` by name, with whether it is a directory, in byte
/// order of the names; a missing directory has none.
fn entries(dir: &Path) -> io::Result<Vec<(String, bool)>> {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in read {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_file() {
            found.push((
                entry.file_name().to_string_lossy().into_owned(),
                kind.is_dir(),
            ));
        }
    }
    found.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Ok(found)
}

/// Every `.kdl` document under the period's directory, sorted by its
/// path from the family directory. Files that are not `.kdl` are never
/// locked content; a missing period directory holds no documents.
pub fn sources(period: &Period, changelog: &Path) -> io::Result<Vec<Document>> {
    let mut found = Vec::new();
    let family = changelog.join(period.family);
    walk(&period.dir(changelog), &family, &mut found)?;
    found.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    Ok(found)
}

/// Every `.kdl` file under `dir`, keyed by its path from `family`.
fn walk(dir: &Path, family: &Path, found: &mut Vec<Document>) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&path, family, found)?;
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "kdl") {
            let bytes = std::fs::read(&path)?;
            let relative = path.strip_prefix(family).unwrap_or(&path);
            found.push(Document {
                path: components(relative),
                bytes,
            });
        }
    }
    Ok(())
}

/// A path with `/` separators, as a lock keys its documents.
fn components(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// What stood at a lock's path before a regeneration wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prior {
    /// No file was there.
    Absent,
    /// A usable lock stood there.
    Valid,
    /// A file stood there that could not be used, for the named reason.
    Unusable(Reason),
}

impl Prior {
    /// The prior state as a report spells it.
    pub fn spelled(self) -> &'static str {
        match self {
            Prior::Absent => "absent",
            Prior::Valid => "valid",
            Prior::Unusable(reason) => reason.as_str(),
        }
    }
}

/// What a regeneration did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The lock was written; what stood there before, the source
    /// fingerprint, and how many documents it holds.
    Written {
        prior: Prior,
        fingerprint: Fingerprint,
        files: usize,
    },
    /// The lock already held exactly these bytes.
    Unchanged {
        fingerprint: Fingerprint,
        files: usize,
    },
    /// The period holds no documents; its lock was deleted.
    Deleted,
    /// The period holds no documents and no lock stands there.
    Nothing,
}

/// Regenerate one period's lock from its sources: the lock of whatever
/// `.kdl` documents sit under the period directory, written through a
/// temporary sibling and a rename, so a failure leaves whatever stood
/// there untouched and never a partial file. A period with no
/// documents keeps no lock: one that stands is deleted.
pub fn regenerate(changelog: &Path, period: &Period, identity: Compat) -> io::Result<Outcome> {
    let documents = sources(period, changelog)?;
    let path = period.lock(changelog);
    if documents.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(Outcome::Deleted),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Outcome::Nothing),
            Err(error) => Err(error),
        };
    }
    let files = documents.len();
    let lock = Lock::new(period.clone(), documents);
    let digest = lock.fingerprint();
    let bytes = lock.encode(identity);
    let existing = match std::fs::read(&path) {
        Ok(existing) => Some(existing),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if existing.as_deref() == Some(&bytes[..]) {
        return Ok(Outcome::Unchanged {
            fingerprint: digest,
            files,
        });
    }
    let prior = match &existing {
        None => Prior::Absent,
        Some(existing) => match decode(existing, period, identity) {
            Ok(_) => Prior::Valid,
            Err(invalid) => Prior::Unusable(invalid.reason()),
        },
    };
    replace(&path, &bytes)?;
    Ok(Outcome::Written {
        prior,
        fingerprint: digest,
        files,
    })
}

/// Write `bytes` to `path` through a temporary sibling and a rename;
/// a failure removes the temporary and leaves `path` as it was.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".relmap-tmp");
    let temporary = PathBuf::from(temporary);
    if let Err(error) =
        std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, path))
    {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}
