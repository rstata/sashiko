+++
title = "Tenant API and public API surface"
paths = ["core/tenant/", "core/service/api/", "core/javaapi/", "core/shared/apiannotations/", "publications/", "projects/viaduct/oss/core/tenant/", "projects/viaduct/oss/core/service/api/", "projects/viaduct/oss/core/javaapi/", "projects/viaduct/oss/publications/", "*.api", "**/*.api"]
symbols = ["StableApi", "ExperimentalApi", "InternalApi", "Resolver", "TenantUsageException", "UnsetFieldException", "ErroneousFieldException"]
+++
# Tenant API: maintainer notes

- The tenant API and `viaduct.service.api` are published OSS artifacts. Changes to public signatures must be reflected in the BCV `*.api` dumps; removing or changing a `@StableApi` member needs a deprecation path. Each public declaration carries exactly one of `@StableApi`, `@ExperimentalApi`, `@InternalApi` (detekt `SingleApiAnnotation`, `ApiAnnotationConflict`).
- Prefer composable, surgically defined features over bundled ones; keep IT-stack integration (service clients) behind SPIs rather than in core Viaduct.
- Do not put implementation details in the GraphQL schema. `@resolver` is the only sanctioned implementation directive; resolver-to-field mapping belongs in code (`@Resolver`, generated bases), other config in YAML under `src/main/viaduct`.
- Framework code that detects tenant misuse throws `TenantUsageException` (or `UnsetFieldException` / `ErroneousFieldException`); tenant code throws natural exceptions.
- A resolver may only read fields covered by its required selection set (`objectValueFragment`/`queryValueFragment`); reading outside it yields `UnsetFieldException` at runtime.
