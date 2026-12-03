+++
title = "Tenant modules (treehouse projects/viaduct/modules)"
paths = ["projects/viaduct/modules/", "projects/viaduct/common/", "*.graphqls", "**/*.graphqls"]
symbols = []
+++
# Tenant modules: maintainer notes

- New code uses the Modern tenant API; Modern resolver bodies must not directly or indirectly call Classic resolver APIs.
- New schema fields are nullable by default. Non-null to nullable is a breaking change for clients; `!` is only for fields the type system guarantees (for example `id: ID!`).
- Use `suspend` functions; do not create a `CoroutineScope` or use `runBlocking`; avoid blocking calls in resolvers; `parallelMap` results must be materialized (`.toList()`).
- Batch resolvers must return results in input order with one result per input.
- Do not leak backend error messages or PII into GraphQL errors.
