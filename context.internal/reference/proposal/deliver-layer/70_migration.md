# Migration sketch, per repository kind

The migrations of Skerry and Stadga instantiate a general sequence:

1. **Adopt history.** For a repository with no release tags, baseline
   releases are sealed at the migration tip per line, recorded as
   baseline releases ("nothing was published before this point").
   Repositories with tags adopt them per line instead.
2. **Declare the map.** Components and parts from the manifests;
   bindings and runtime relationships as edges; Terraform stacks,
   schemas and other non-code delivery inputs as declared inputs.
   Declared `generate` actions name the layer's generators.
3. **Declare lines and channels.** One release line per deployable;
   channels per the repository's promotion shape (two-channel,
   production-only, or otherwise).
4. **Declare providers, targets and environments.** Deployables
   name their targets (provider, compute kind, environment
   instances); managed-service dependencies become edges to
   declared external services; the local substitutes that keep
   dev and test off the real services are declared with them
   (`62_providers.md`). A single-provider repository declares one
   provider and is done — this step must not grow teeth for it.
5. **Replace the gates.** Per-directory version files become changelog
   release records; the gate-reading code is deleted, not ported.
6. **Port the delivery legs.** Readiness, planning, artifacts,
   delivery, status, credentials — semantics preserved, pinned by
   fixtures converted from the tools' existing snapshot cases.
7. **Delete with a record.** Every deleted piece is mapped to its
   replacement home (relmap, the layer, or kept repository-local) in a
   replacement record committed with the deletion, so the deletion is
   auditable and nothing silently loses a home.

Each migration also records a dated baseline of the repository's lint
warnings at cutover, so the migrated tree is judged against a
recorded starting point rather than an imagined clean one.

Per kind (`60_taxonomy.md`): a single service stops after step 5 and
ports almost nothing; a library fleet stops after step 2; the
app-plus-edge and data-heavy kinds exercise artifact kinds the two
motivating migrations do not; the mixed-language kind exercises
per-ecosystem versioning; the infrastructure kind exercises plan/apply
delivery. Provider-heavy repositories (the Keel/Spar shape) are the
stress case for step 4 and are not among the motivating migrations.
