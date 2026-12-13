//! One invocation's loaded repository: the root, the changelog
//! configuration, the classified map and the changelog index, each
//! read at most once and only when a verb first asks for it.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;

use changelog_model::{Declared, Families, Settled};
use diagnostics::{ExitClass, Failure};

use crate::Indexing;
use crate::vet::{self, Changelog, Mapped};

/// The diagnostics a session has written, so a note two readings of
/// the same sources both raise is shown once.
pub(crate) type Shown = Rc<RefCell<BTreeSet<String>>>;

/// What a session loads, as its trace counts it.
#[derive(Clone, Copy)]
pub(crate) enum Facet {
    /// The map documents read, their model built, and the repository
    /// walked and classified against it.
    Map,
    /// The changelog configuration read and settled.
    Config,
    /// The changelog family indexed.
    Index,
}

impl Facet {
    const ALL: [Facet; 3] = [Facet::Map, Facet::Config, Facet::Index];

    fn name(self) -> &'static str {
        match self {
            Facet::Map => "map",
            Facet::Config => "config",
            Facet::Index => "index",
        }
    }
}

/// The repository one verb works over. A load that fails is written
/// to stderr once and fails every later ask for the same facet.
pub(crate) struct Session<'a> {
    asked: Option<PathBuf>,
    indexing: &'a Indexing,
    /// The changelog families the verb reads.
    families: Families,
    shown: Shown,
    root: OnceCell<Result<PathBuf, ExitClass>>,
    settled: OnceCell<Result<Settled, ExitClass>>,
    mapped: OnceCell<Result<Mapped, ExitClass>>,
    changelog: OnceCell<Result<Changelog, ExitClass>>,
    declared: OnceCell<Result<Declared, ExitClass>>,
    loads: [Cell<usize>; 3],
}

impl<'a> Session<'a> {
    /// A session over the repository at `root` (the current directory
    /// when `None`), indexing the changelog's `families`.
    pub(crate) fn new(root: Option<PathBuf>, indexing: &'a Indexing, families: Families) -> Self {
        Self {
            asked: root,
            indexing,
            families,
            shown: Shown::default(),
            root: OnceCell::new(),
            settled: OnceCell::new(),
            mapped: OnceCell::new(),
            changelog: OnceCell::new(),
            declared: OnceCell::new(),
            loads: Default::default(),
        }
    }

    /// The root as the command line gave it.
    pub(crate) fn asked(&self) -> Option<&std::path::Path> {
        self.asked.as_deref()
    }

    pub(crate) fn indexing(&self) -> &'a Indexing {
        self.indexing
    }

    pub(crate) fn families(&self) -> Families {
        self.families
    }

    pub(crate) fn shown(&self) -> Shown {
        Rc::clone(&self.shown)
    }

    /// Count one load of `facet`.
    pub(crate) fn loaded(&self, facet: Facet) {
        let count = &self.loads[facet as usize];
        count.set(count.get() + 1);
    }

    /// The canonical repository root.
    pub(crate) fn root(&self) -> Result<&PathBuf, Failure> {
        once(&self.root, || {
            crate::paths::open_root(self.asked.as_deref())
                .map_err(|exit| Failure::reported(exit.class()))
        })
    }

    /// The changelog configuration, its layers merged over the
    /// built-in core layer.
    pub(crate) fn settled(&self) -> Result<&Settled, Failure> {
        once(&self.settled, || {
            self.loaded(Facet::Config);
            vet::settle(self.root()?, &self.shown)
        })
    }

    /// The map classified against the repository's files, its
    /// identifiers resolved and its graph built.
    pub(crate) fn mapped(&self) -> Result<&Mapped, Failure> {
        once(&self.mapped, || vet::map_of(self))
    }

    /// The changelog index of the session's families, vetted as `vet
    /// changelog` vets it but for the names it uses and its text limits.
    pub(crate) fn changelog(&self) -> Result<&Changelog, Failure> {
        once(&self.changelog, || vet::changelog_of(self))
    }

    /// Whether the whole changelog is loaded already.
    pub(crate) fn holds_changelog(&self) -> bool {
        self.changelog.get().is_some_and(Result::is_ok)
    }

    /// The changes, releases and configuration the changelog declares,
    /// from the session's one index.
    pub(crate) fn declared(&self) -> Result<&Declared, Failure> {
        once(&self.declared, || vet::declared_of(self))
    }

    /// Hold `mapped` as the session's map where none is loaded yet: a
    /// map `vet map` classified, which reads as the session would.
    pub(crate) fn seed_mapped(&self, mapped: Mapped) {
        let _ = self.mapped.set(Ok(mapped));
    }

    /// Hold `changelog` as the session's changelog where none is loaded
    /// yet: one `vet changelog` read whole, of every family.
    pub(crate) fn seed_changelog(&self, changelog: Changelog) {
        if self.families == Families::All {
            let _ = self.changelog.set(Ok(changelog));
        }
    }

    /// The loaded map, taken out of the session for a caller that needs
    /// it owned for a while; [`Session::seed_mapped`] gives it back.
    pub(crate) fn take_mapped(&mut self) -> Option<Mapped> {
        self.mapped.take().and_then(Result::ok)
    }

    /// The classified map, owned, for a caller that keeps it past the
    /// session.
    pub(crate) fn into_mapped(self) -> Result<Mapped, Failure> {
        self.mapped()?;
        Ok(self
            .mapped
            .into_inner()
            .and_then(Result::ok)
            .expect("the map loaded just above"))
    }

    /// Write the trace's closing line: how often each facet loaded.
    pub(crate) fn trace(&self) {
        if !self.indexing.trace {
            return;
        }
        let counts: Vec<String> = Facet::ALL
            .iter()
            .map(|facet| format!("{}={}", facet.name(), self.loads[*facet as usize].get()))
            .collect();
        eprintln!("trace: session {}", counts.join(" "));
    }
}

/// The value `cell` holds, loaded with `load` on the first ask. A
/// failed load is remembered by its exit stratum: the failure goes to
/// the first asker, which writes it, and every later ask fails in the
/// same stratum without reading again.
fn once<T>(
    cell: &OnceCell<Result<T, ExitClass>>,
    load: impl FnOnce() -> Result<T, Failure>,
) -> Result<&T, Failure> {
    let mut failed = None;
    let held = cell.get_or_init(|| {
        load().map_err(|failure| {
            let class = failure.class();
            failed = Some(failure);
            class
        })
    });
    match (held, failed) {
        (Ok(value), _) => Ok(value),
        (Err(_), Some(failure)) => Err(failure),
        (Err(class), None) => Err(Failure::reported(*class)),
    }
}
