+++
title = "Service and tenant bootstrap"
paths = ["core/service/", "core/shared/bootstrap/", "core/engine/runtime/src/main/kotlin/viaduct/engine/runtime/tenantloading/", "projects/viaduct/oss/core/service/", "projects/viaduct/oss/core/shared/bootstrap/"]
symbols = ["TenantModuleInjectorFactory", "ModuleConfigBootstrapper", "ExecutionRegistryConfigSourceCollector", "ModuleResolvers", "SchemaScopedModule", "ExecutionRegistryConfigFile"]
+++
# Service and bootstrap: maintainer notes

- Tenant bootstrap is file-based: build tooling emits `ExecutionRegistryConfigFile` JSON under `META-INF/viaduct/execution-manifest/module/<module-id>/generated/<generator-plugin-id>/`. Do not add a resolver-class scanning fallback or restore `TenantAPIBootstrapper`.
- Config identity is `<tenantName, apiName>`; duplicates fail in the collector and again in `ModuleConfigBootstrapper`, including caller-supplied lists. One injector per tenant name; all non-null `bootstrapClass` values for a tenant must agree.
- Executor factories need a `(CodeInjector, ExecutionRegistryConfigFile)` constructor, or `(CodeInjector, String, ExecutionRegistryConfigFile)` when `grtPackagePrefix` is supplied.
- Built-ins (`Query.node`, `Query.nodes`, `@namespaceType`) bootstrap in a separate pass; tenant configs must not be able to replace them.
- Entries absent from the schema are filtered; duplicate coordinates within a module raise `TenantModuleException` and the module is skipped. Strict missing-resolver validation is on by default; a change that weakens it needs justification.
