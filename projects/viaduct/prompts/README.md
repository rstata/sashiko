# Viaduct Review Prompts (DRAFT)

First-party prompts for Sashiko's Viaduct review, used by the `viaduct`
project profile (`--project viaduct`). `build.rs` compiles this directory into
the prompt bundle under the `viaduct/` namespace.

Viaduct is Airbnb's GraphQL server framework (Kotlin, JVM). The repository
root this profile expects is `projects/viaduct/oss` (the open-source engine,
tenant API and service layer, mirrored to github.com/airbnb/viaduct), but the
maintainer notes also cover tenant modules under `projects/viaduct/modules`
when the profile is run against the whole treehouse checkout.

## Layout

| Path | Loaded by |
|---|---|
| `review-core.md` | Orientation: what Viaduct is, which defect classes matter, and how to review engine and tenant changes |
| `severity.md` | The verification stages |
| `false-positive-guide.md` | The verification stages |
| `inline-template.md` | The inline report stage (GitHub/GHE pull-request Markdown) |
| `maintainers/*.md` | Maintainer notes, selected per patch by their `paths` and `symbols` front matter |

Sources: `projects/viaduct/CLAUDE.md`, `oss/AGENTS.md`,
`oss/core/engine/AGENTS.md`, `oss/core/engine/runtime2/AGENTS.md`,
`oss/impldocs/{testing-guidance,exception-hierarchy,tenant-api-design-principles}.md`,
`oss/detekt-viaduct.yml`, `oss/ALLOWED_DEPS`, `modules/CLAUDE.md`,
`.claude/rules/graphql-schema-nullability.md`.
