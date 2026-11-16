# Provisional decisions

Each item below is the current best understanding, adopted for
planning, and revisitable by the design pass.

1. **Name: `deliver`** (provisional). A verb, matching the vocabulary
   the fleet already uses for this step. Alternatives considered: a
   family-prefixed name for unambiguous installation, or a standalone
   name if the layer later moves to its own repository.
2. **Whole contract generator moves in** (provisional). Not just its
   coupling to the topology model: the full tool, including account
   schema handling, moves to the layer in both motivating migrations.
3. **Bootstrap tools move in** (provisional). The one-shot platform
   provisioning tools are in scope, overriding an earlier lean toward
   leaving them in place as repository-local operations tooling.
4. **Own version line, starting 0.1.0** (provisional). The layer is an
   independent component with its own release line and version, not
   tied to the relmap CLI's version.
5. **Line and channel mapping** (provisional). One release line per
   deployable. In the two-channel shape: staging maps to the preview
   channel, production to the stable channel. The per-directory
   `release.toml` version records become changelog release records,
   and the release tool's gate reading is deleted rather than ported.
6. **Migrated file formats kept** (provisional). The account-layout
   and state-snapshot file formats the migrated tools already read are
   kept as-is initially; no format redesign inside a migration.
