//! Which cases of a suite may share one invocation of its engine, and
//! what a batch of them needs of the host: the providers its cases
//! require with the ones those need, and every claim of the suite and
//! of those providers.

use std::collections::BTreeSet;

use run_model::providers::{Check, Lock, LockScope, Memory, Needs, Provider};
use run_model::{local_name, namespace_of};

use crate::cases::Case;
use crate::enumerate::case_matches;
use crate::model::{self, Claim, Share, Suite, Tests};

/// The token of a case that does not touch a state scope.
pub const UNTOUCHED: &str = "none";

/// The most characters of a state token a batch's key spells out.
const TOKEN_SHOWN: usize = 24;

/// What keeps a case's batch apart from the suite's others. Cases with
/// equal keys may share an invocation, unless the key says `solo`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// The providers the case requires beyond the suite's own.
    pub providers: Vec<String>,
    /// The token of each scope shared only among equal tokens, where
    /// the case touches the scope.
    pub tokens: Vec<(String, String)>,
    /// The case runs alone: a label says so, or it touches a scope no
    /// two cases may share.
    pub solo: bool,
}

impl Key {
    /// The key of one case of `suite`.
    pub fn of(tests: &Tests, suite: &Suite, case: &Case) -> Key {
        let providers: Vec<String> = case
            .requires
            .iter()
            .filter(|provider| !suite.requires.contains(provider))
            .cloned()
            .collect();
        let mut tokens: Vec<(String, String)> = Vec::new();
        let mut solo = suite.labels.iter().any(|label| {
            label.solo
                && label
                    .cases
                    .iter()
                    .any(|pattern| case_matches(pattern, &case.id))
        });
        for provider in chain(tests, case.requires.iter().map(String::as_str)) {
            for (scope, share) in &provider.states {
                let token = case.state.get(scope).map_or(UNTOUCHED, String::as_str);
                if token == UNTOUCHED {
                    continue;
                }
                match share {
                    Share::Any => {}
                    Share::Same => tokens.push((scope.clone(), token.to_owned())),
                    Share::Solo => solo = true,
                }
            }
        }
        tokens.sort();
        tokens.dedup();
        Key {
            providers,
            tokens,
            solo,
        }
    }

    /// The key as a task id carries it: `.` for a case nothing keeps
    /// apart, else its parts joined by commas. A token is spelled out
    /// as far as a task id can hold it; two keys that read alike are
    /// still two batches.
    pub fn shown(&self, suite: &Suite) -> String {
        let namespace = namespace_of(&suite.name);
        let mut parts: Vec<String> = Vec::new();
        if !self.providers.is_empty() {
            let names: Vec<&str> = self
                .providers
                .iter()
                .map(|provider| {
                    if namespace_of(provider) == namespace {
                        local_name(provider)
                    } else {
                        provider.as_str()
                    }
                })
                .collect();
            parts.push(names.join("+"));
        }
        for (scope, token) in &self.tokens {
            let token: String = token
                .chars()
                .take(TOKEN_SHOWN)
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || "._-".contains(ch) {
                        ch
                    } else {
                        '_'
                    }
                })
                .collect();
            parts.push(format!("{scope}={token}"));
        }
        if self.solo {
            parts.push("solo".to_owned());
        }
        if parts.is_empty() {
            ".".to_owned()
        } else {
            parts.join(",")
        }
    }

    /// Why two keys cannot share a batch, in words.
    pub fn apart(&self, other: &Key) -> &'static str {
        if self.providers != other.providers {
            "they require different providers"
        } else if self.tokens != other.tokens {
            "their state tokens differ in a scope shared only among equal tokens"
        } else {
            "one of them runs alone"
        }
    }
}

/// The named providers with every provider they need, a needed one
/// before the one that needs it; a circle ends where it closes.
pub fn chain<'a>(
    tests: &'a Tests,
    names: impl Iterator<Item = &'a str>,
) -> Vec<&'a model::Provider> {
    fn visit<'a>(
        tests: &'a Tests,
        name: &str,
        seen: &mut BTreeSet<String>,
        out: &mut Vec<&'a model::Provider>,
    ) {
        if !seen.insert(name.to_owned()) {
            return;
        }
        let Some(provider) = tests.providers.get(name) else {
            return;
        };
        for need in &provider.needs {
            visit(tests, need, seen, out);
        }
        out.push(provider);
    }
    let names: BTreeSet<&str> = names.collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for name in names {
        visit(tests, name, &mut seen, &mut out);
    }
    out
}

fn check(check: &model::Check) -> Check {
    Check {
        argv: check.argv.clone(),
        ok: check.ok.clone(),
    }
}

/// What a batch of `suite` whose cases require `requires` needs of the
/// host before it may start.
pub fn needs<'a>(
    tests: &'a Tests,
    suite: &Suite,
    requires: impl Iterator<Item = &'a str>,
) -> Needs {
    let mut out = Needs::default();
    let mut claim = |by: String, claims: &[Claim]| {
        for claim in claims {
            match claim {
                Claim::Memory { bytes, advisory } => out.memory.push(Memory {
                    bytes: *bytes,
                    advisory: *advisory,
                    by: by.clone(),
                }),
                Claim::Lock { key, scope, count } => {
                    let scope = match scope {
                        model::LockScope::Run => LockScope::Run,
                        model::LockScope::Checkout => LockScope::Checkout,
                        model::LockScope::Host => LockScope::Host,
                    };
                    // One lock is held once, whoever else names it; of
                    // two counts the smaller holds, and a lock written
                    // without one has one holder.
                    match out
                        .locks
                        .iter_mut()
                        .find(|held| held.key == *key && held.scope == scope)
                    {
                        Some(held) => {
                            held.count = match (held.count, count) {
                                (Some(one), Some(other)) => Some(one.min(*other)),
                                _ => None,
                            };
                        }
                        None => out.locks.push(Lock {
                            key: key.clone(),
                            scope,
                            by: by.clone(),
                            count: *count,
                        }),
                    }
                }
                Claim::Exclusive => out.exclusive_by.push(by.clone()),
            }
        }
    };
    claim(format!("suite {}", suite.name), &suite.claims);
    let providers = chain(tests, requires);
    for provider in &providers {
        claim(format!("provider {}", provider.name), &provider.claims);
    }
    out.providers = providers
        .into_iter()
        .map(|provider| Provider {
            name: provider.name.clone(),
            kind: provider.kind.as_str(),
            platforms: provider.platforms.clone(),
            probe: provider.probe.as_ref().map(check),
            precondition: provider.precondition.as_ref().map(check),
            clean: provider.clean.as_ref().map(check),
        })
        .collect();
    out
}
